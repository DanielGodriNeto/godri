//! The browser side of page translation: checks the request, reads the tab, calls the model off
//! the UI thread and hands the result to the reading view. The rules live in `translate`.

use crate::{assistant, assistant_model, reader, translate, unix_now, Browser, UserEvent};

/// A translation that got no answer for this long is forgotten, so the button cannot stay stuck.
const STALE_SECS: i64 = 240;

impl Browser {
    fn translate_reply(&self, json: &str) {
        if let Some(ui) = &self.ui {
            let _ = ui.evaluate_script(&format!("window.godri && window.godri.onTranslate && window.godri.onTranslate({json})"));
        }
    }

    fn translate_busy(&self) -> bool {
        self.translating.as_ref().is_some_and(|(_, since, _)| unix_now() - since < STALE_SECS)
    }

    /// "Traduzir" for tab `id`. Nothing is read from the page and nothing is sent to a model unless the
    /// user chose a model, the tab is a normal web tab (or the user said yes for an agent tab) and no other
    /// translation is running.
    pub(crate) fn translate_ask(&mut self, req: u64, id: u32, lang: &str, confirmed: bool) {
        if translate::language_name(lang).is_none() {
            return self.translate_reply(&assistant::error_json(req, "Esse idioma não está disponível."));
        }
        if self.model.settings.ai_provider().is_none() {
            return self.translate_reply(&assistant::error_json(req, "Nenhum modelo de IA está configurado. Escolha um em Configurações, na parte de IA. Nada foi enviado."));
        }
        let Some(tab) = self.model.tabs.assistant_tab(id) else {
            return self.translate_reply(&assistant::error_json(req, "Não encontrei a aba."));
        };
        if assistant::needs_consent(tab.agent, tab.private) && !confirmed {
            return self.translate_reply(&assistant::consent_json(req, &[(tab.id, tab.title.clone())]));
        }
        if !tab.readable {
            return self.translate_reply(&assistant::error_json(req, "Só dá para traduzir páginas web abertas em abas Chromium (não hibernadas)."));
        }
        if self.translate_busy() {
            return self.translate_reply(&assistant::error_json(req, "Espere a tradução anterior terminar."));
        }
        self.translating = Some((req, unix_now(), lang.to_string()));
        if !self.model.tabs.read_for_translation(req, id) {
            self.translate_page(req, id, "", "");
        }
    }

    /// The tab's text arrived: it goes to the model on a worker thread.
    pub(crate) fn translate_page(&mut self, req: u64, id: u32, url: &str, json: &str) {
        let Some((_, _, lang)) = self.translating.clone().filter(|(r, _, _)| *r == req) else { return };
        let page = reader::parse(json).and_then(|article| assistant::page_from_article(id, url, &article));
        let Some(page) = page else { return self.translate_end(req, &assistant::error_json(req, "Não achei texto para traduzir nesta página.")) };
        let (Some(language), Some(nonce)) = (translate::language_name(&lang), assistant::fresh_nonce()) else {
            return self.translate_end(req, &assistant::error_json(req, "Não foi possível proteger o pedido; nada foi enviado."));
        };
        let proxy = self.proxy.clone();
        let provider = self.model.settings.ai_provider();
        let boost = self.model.settings.ai_boost();
        let url = page.url.clone();
        std::thread::spawn(move || {
            let ask = |system: &str, user: &str| assistant_model::ask_model(provider.as_ref(), &crate::ai_boost::boosted_system(system, boost.as_deref()), user);
            let json = match translate::translate(&page, language, &nonce, ask) {
                Ok(done) => translate::done_json(req, &done, &lang, &url),
                Err(error) => assistant::model_error_json(req, &error),
            };
            let _ = proxy.send_event(UserEvent::TranslateDone(req, json));
        });
    }

    pub(crate) fn translate_done(&mut self, req: u64, json: &str) {
        self.translate_end(req, json);
    }

    /// Ends request `req` (when it is still the current one) and shows `json`.
    fn translate_end(&mut self, req: u64, json: &str) {
        if self.translating.as_ref().is_some_and(|(r, _, _)| *r == req) {
            self.translating = None;
            self.translate_reply(json);
        }
    }
}
