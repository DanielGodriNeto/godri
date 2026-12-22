//! Browser side of natural-language tab commands (docs/ASSISTANT.md): asks the model for a
//! plan from the workspace tabs (id, title and host only), keeps it waiting for Aplicar,
//! applies the allowed operations through `UiCommand` and restores a snapshot on Desfazer.

use crate::assistant::{self, PlanStep};
use crate::assistant_model::{self, ModelError};
use crate::commands::UiCommand as C;
use crate::tabs::TabsSnapshot;
use crate::Browser;

/// A model call that has not answered after this long no longer blocks a new plan request.
const STALE_SECS: i64 = 120;

#[derive(Clone)]
struct Pending {
    req: u64,
    steps: Vec<PlanStep>,
}

/// Plan waiting for Aplicar, the last applied plan's snapshot and the in-flight model call.
#[derive(Default)]
pub struct State {
    /// Request, start time and whether its provider is remote (cloud warning).
    waiting: Option<(u64, i64, bool)>,
    pending: Option<Pending>,
    undo: Option<TabsSnapshot>,
}

impl Browser {
    fn tabs_plan_reply(&self, json: &str) {
        if let Some(ui) = &self.ui {
            let _ = ui.evaluate_script(&format!(
                "window.godri && window.godri.onAssistantPlan && window.godri.onAssistantPlan({json})"
            ));
        }
    }

    fn tabs_plan_error(&self, req: u64, message: &str) {
        self.tabs_plan_reply(&serde_json::json!({ "req": req, "status": "error", "message": message }).to_string());
    }

    /// Builds the prompt from the active workspace tabs and asks the model on a worker thread.
    /// Nothing changes until the user presses Aplicar.
    pub(crate) fn tabs_plan_request(&mut self, req: u64, text: &str) {
        let request = match assistant::clean_tab_request(text) {
            Ok(r) => r,
            Err(message) => return self.tabs_plan_error(req, message),
        };
        let now = crate::unix_now();
        if self.tabs_plans.waiting.is_some_and(|(_, since, _)| now - since < STALE_SECS) {
            return self.tabs_plan_error(req, "Espere o plano anterior.");
        }
        let provider = self.model.settings.ai_provider();
        if provider.is_none() {
            return self.tabs_plan_reply(&assistant::plan_error_json(req, &ModelError::NotConfigured));
        }
        let tabs = self.model.tabs.plan_tabs();
        if tabs.is_empty() {
            return self.tabs_plan_error(req, "Não há abas neste espaço para planejar.");
        }
        let Some(nonce) = assistant::fresh_nonce() else {
            return self.tabs_plan_error(req, "Não foi possível proteger o pedido; nada foi enviado.");
        };
        let prompt = assistant::build_plan_prompt(&request, &tabs, &nonce);
        let cloud = provider.as_ref().is_some_and(|p| p.is_cloud());
        self.tabs_plans.waiting = Some((req, now, cloud));
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let answer = assistant_model::ask_model(provider.as_ref(), &prompt.system, &prompt.user)
                .map_err(|error| assistant::plan_error_json(req, &error));
            let _ = proxy.send_event(crate::UserEvent::AssistantTabsAnswer(req, answer));
        });
    }

    /// The model answered: the raw plan is validated against the live tabs before the UI sees it.
    pub(crate) fn tabs_plan_answer(&mut self, req: u64, answer: Result<String, String>) {
        let Some((want, _, cloud)) = self.tabs_plans.waiting else { return };
        if want != req {
            return;
        }
        self.tabs_plans.waiting = None;
        let reply = match answer {
            Err(json) => json,
            Ok(raw) => {
                let tabs = self.model.tabs.plan_tabs();
                match assistant::parse_plan(&raw, &tabs) {
                    Ok(steps) => {
                        self.tabs_plans.pending = Some(Pending { req, steps: steps.clone() });
                        assistant::plan_json(req, &steps, cloud)
                    }
                    Err(error) => assistant::plan_parse_error_json(req, error),
                }
            }
        };
        self.tabs_plan_reply(&reply);
    }

    /// Applies the pending plan of `req` through the allowed tab commands. Revalidates the
    /// whole plan against the live tabs first; closing more than 10 tabs needs `confirmed`.
    pub(crate) fn tabs_plan_apply(&mut self, req: u64, confirmed: bool) {
        let Some(pending) = self.tabs_plans.pending.clone().filter(|p| p.req == req) else {
            return self.tabs_plan_error(req, "O plano expirou. Gere um novo plano.");
        };
        let tabs = self.model.tabs.plan_tabs();
        let steps = match assistant::check_steps(&pending.steps, &tabs) {
            Ok(steps) => steps,
            Err(error) => {
                self.tabs_plans.pending = None;
                return self.tabs_plan_reply(&assistant::plan_parse_error_json(req, error));
            }
        };
        if assistant::needs_second_confirm(&steps) && !confirmed {
            return self.tabs_plan_reply(&assistant::confirm_json(req, assistant::close_count(&steps)));
        }
        let now = crate::unix_now();
        let snapshot = self.model.tabs.snapshot();
        let mut groups: Vec<(u32, Option<String>)> = tabs.iter().map(|t| (t.id, t.group.clone())).collect();
        for step in &steps {
            let mut cmds: Vec<C> = Vec::new();
            match step.op.as_str() {
                "group" => {
                    for id in &step.ids {
                        cmds.push(C::SetGroup { id: *id, group: Some(step.arg.clone()) });
                        if let Some(entry) = groups.iter_mut().find(|(tab, _)| tab == id) {
                            entry.1 = Some(step.arg.clone());
                        }
                    }
                }
                "name_group" => {
                    let from = groups.iter().find(|(tab, _)| *tab == step.ids[0]).and_then(|(_, group)| group.clone());
                    if let Some(from) = from {
                        cmds.push(C::GroupRename { from: from.clone(), to: step.arg.clone() });
                        for (_, group) in groups.iter_mut() {
                            if group.as_deref() == Some(from.as_str()) {
                                *group = Some(step.arg.clone());
                            }
                        }
                    }
                }
                "move_workspace" => {
                    for id in &step.ids {
                        cmds.push(C::SetWorkspace { id: *id, workspace: step.arg.clone() });
                    }
                }
                "pin" => {
                    let pinned = step.arg == "true";
                    for id in &step.ids {
                        cmds.push(C::Pin { id: *id, pinned });
                    }
                }
                "close" => {
                    for id in &step.ids {
                        cmds.push(C::Close { id: *id });
                    }
                }
                _ => {}
            }
            for cmd in cmds {
                let _ = self.model.dispatch(cmd, now);
            }
        }
        self.tabs_plans.undo = Some(snapshot);
        self.tabs_plans.pending = None;
        self.push_state();
        self.tabs_plan_reply(&assistant::status_json(req, "applied"));
    }

    /// Restores the snapshot taken before the last applied plan.
    pub(crate) fn tabs_plan_undo(&mut self, req: u64) {
        let Some(snapshot) = self.tabs_plans.undo.take() else {
            return self.tabs_plan_error(req, "Não há nada para desfazer.");
        };
        let settings = self.model.settings.clone();
        self.model.tabs.restore_snapshot(&snapshot, &settings);
        self.push_state();
        self.tabs_plan_reply(&assistant::status_json(req, "undone"));
    }
}
