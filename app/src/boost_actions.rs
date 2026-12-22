//! Core side of per-site Boosts: reading/saving the active site's Boost, applying it live
//! and turning a zapped element selector into a saved rule.

use serde::Serialize;

use crate::boosts::{self, host_of_url, Boost, Selector, MAX_ZAPPED};
use crate::engine::EngineKind;
use crate::model::Model;

const NO_SITE: &str = "Esta página não tem Boost.";
const PRIVATE_REFUSAL: &str = "Aba privada ou do agente: Boosts não são aplicados aqui.";
const SERVO_NOTE: &str = "Boost salvo, mas só é aplicado em abas Chromium na v1.";
const ZAP_CHROMIUM_ONLY: &str = "O modo zap só funciona em abas Chromium abertas. Troque o motor da aba.";
const ZAP_UNAVAILABLE: &str = "Não foi possível iniciar o modo zap nesta página.";
const ZAP_STARTED: &str = "Clique em um elemento da página para escondê-lo. Esc cancela.";
const PAGE_CHANGED: &str = "A página mudou; o seletor foi descartado.";
const ZAP_LIMIT: &str = "Limite de elementos escondidos neste site atingido.";

/// JSON sent to `window.godri.onBoost`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct BoostReply {
    pub status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub boost: Option<Boost>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supported: Option<bool>,
}

impl BoostReply {
    fn error(message: &str) -> Self {
        Self { status: "error", message: Some(message.to_string()), host: None, boost: None, supported: None }
    }

    fn ok(host: String, boost: Boost, supported: bool) -> Self {
        Self { status: "ok", message: None, host: Some(host), boost: Some(boost), supported: Some(supported) }
    }

    pub fn is_ok(&self) -> bool {
        self.status == "ok"
    }
}

impl Model {
    /// Host and Chromium support of the active tab, refusing private, agent and non-web pages.
    fn boost_site(&self) -> Result<(String, bool), &'static str> {
        if !self.tabs.active_persists() {
            return Err(PRIVATE_REFUSAL);
        }
        let host = self.tabs.active_url().and_then(host_of_url).ok_or(NO_SITE)?;
        let supported = self.tabs.active_engine() == Some(EngineKind::Chromium);
        Ok((host, supported))
    }

    fn current_boost(&self, host: &str) -> Boost {
        self.boosts.borrow().get(host).cloned().unwrap_or_else(|| Boost { host: host.to_string(), ..Default::default() })
    }

    /// Current Boost of the active tab's site, with a flag telling whether the engine applies it.
    pub fn boost_get(&self) -> BoostReply {
        let (host, supported) = match self.boost_site() {
            Ok(found) => found,
            Err(message) => return BoostReply::error(message),
        };
        let boost = self.current_boost(&host);
        BoostReply::ok(host, boost, supported)
    }

    /// Replaces the active site's Boost; empty means remove. Saves, then applies live.
    pub fn boost_set(&mut self, incoming: Boost) -> BoostReply {
        let (host, supported) = match self.boost_site() {
            Ok(found) => found,
            Err(message) => return BoostReply::error(message),
        };
        let cleaned = match incoming.cleaned(&host) {
            Ok(boost) => boost,
            Err(message) => return BoostReply::error(message),
        };
        {
            let mut store = self.boosts.borrow_mut();
            match store.set(cleaned) {
                Ok(true) => {}
                Ok(false) => return BoostReply::error(boosts::TOO_MANY_BOOSTS),
                Err(message) => return BoostReply::error(message),
            }
            boosts::save(&store);
        }
        let css = self.boosts.borrow().get(&host).map(Boost::stylesheet).unwrap_or_default();
        self.tabs.apply_boost_style(&css);
        let saved = self.current_boost(&host);
        let mut reply = BoostReply::ok(host, saved, supported);
        if !supported {
            reply.message = Some(SERVO_NOTE.to_string());
        }
        reply
    }

    /// Starts the element picker in the active Chromium page; the click arrives later.
    pub fn boost_zap_start(&self) -> BoostReply {
        let (host, supported) = match self.boost_site() {
            Ok(found) => found,
            Err(message) => return BoostReply::error(message),
        };
        if !supported {
            return BoostReply::error(ZAP_CHROMIUM_ONLY);
        }
        if !self.tabs.start_boost_zap() {
            return BoostReply::error(ZAP_UNAVAILABLE);
        }
        let mut reply = BoostReply::ok(host, self.current_boost(&host), true);
        reply.message = Some(ZAP_STARTED.to_string());
        reply
    }

    /// Adds the selector picked by the user (from `view_id`, page `uri`) to the active site.
    pub fn boost_picked(&mut self, view_id: u64, uri: &str, raw: &str) -> BoostReply {
        let (host, supported) = match self.boost_site() {
            Ok(found) => found,
            Err(message) => return BoostReply::error(message),
        };
        if self.tabs.active_view_id() != Some(view_id) || host_of_url(uri).as_deref() != Some(host.as_str()) {
            return BoostReply::error(PAGE_CHANGED);
        }
        let Some(selector) = Selector::new(raw) else {
            return BoostReply::error(boosts::SELECTOR_REFUSED);
        };
        {
            let mut store = self.boosts.borrow_mut();
            let mut boost = store.get(&host).cloned().unwrap_or_else(|| Boost { host: host.clone(), ..Default::default() });
            if !boost.zapped.contains(&selector) {
                if boost.zapped.len() >= MAX_ZAPPED {
                    return BoostReply::error(ZAP_LIMIT);
                }
                boost.zapped.push(selector);
            }
            if let Err(message) = store.set(boost) {
                return BoostReply::error(message);
            }
            boosts::save(&store);
        }
        let css = self.boosts.borrow().get(&host).map(Boost::stylesheet).unwrap_or_default();
        self.tabs.apply_boost_style(&css);
        BoostReply::ok(host.clone(), self.current_boost(&host), supported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boosts::Hsl;

    #[test]
    fn reply_serializes_status_and_boost() {
        let mut b = Boost { host: "a.com".into(), dark: true, ..Default::default() };
        b.tint = Some(Hsl { h: 10.0, s: 50.0, l: 40.0 });
        let json = serde_json::to_value(BoostReply::ok("a.com".into(), b, true)).unwrap();
        assert_eq!(json["status"], "ok");
        assert_eq!(json["host"], "a.com");
        assert_eq!(json["supported"], true);
        assert_eq!(json["boost"]["dark"], true);
        let err = serde_json::to_value(BoostReply::error("x")).unwrap();
        assert_eq!(err["status"], "error");
        assert_eq!(err["message"], "x");
        assert!(err.get("host").is_none());
    }
}
