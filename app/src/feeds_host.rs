//! The browser side of the feed reader: commands from the panel, the refresh worker and the
//! answers pushed back to the UI. The data and rules live in `feeds`.

use crate::commands::UiCommand;
use crate::{feeds, unix_now, Browser, UserEvent};

impl Browser {
    /// Reads the feed files on first use, off the startup path (the Hub starts empty).
    pub(crate) fn ensure_feeds_loaded(&mut self) {
        if !self.feeds_loaded {
            self.feeds = feeds::Hub::load();
            self.feeds_loaded = true;
        }
    }

    /// Handles the feed commands. True when the command was one of them and is done. "Limpar
    /// histórico" is not one, but it also wipes the feed cache, so it is noted here and goes on.
    pub(crate) fn feed_command(&mut self, cmd: &UiCommand) -> bool {
        self.ensure_feeds_loaded();
        match cmd {
            UiCommand::HistoryClear => {
                self.feeds.forget_reading();
                self.feeds.save_items();
                self.push_feeds();
                false
            }
            UiCommand::FeedsGet => self.push_feeds(),
            UiCommand::FeedAdd { url } => self.feed_add(url),
            UiCommand::FeedRemove { id } => {
                if self.feeds.remove(*id) {
                    self.feeds.save_subs();
                    self.feeds.save_items();
                }
                self.push_feeds();
                true
            }
            UiCommand::FeedRefresh => {
                let jobs = self.feeds.start_round(unix_now(), true);
                if jobs.is_empty() {
                    self.toast(if self.feeds.has_subs() { "Os feeds já estão sendo atualizados." } else { "Você ainda não assinou nenhum feed." });
                } else {
                    self.spawn_round(jobs);
                }
                self.push_feeds();
                true
            }
            UiCommand::FeedRead { feed, key } => {
                if self.feeds.mark_read(*feed, key.as_deref()) {
                    self.feeds.save_items();
                }
                self.push_feeds();
                true
            }
            UiCommand::FeedDetect => {
                if !self.model.tabs.detect_feeds() {
                    self.toast("Não consigo procurar feeds nesta aba.");
                }
                true
            }
            _ => false,
        }
    }

    fn feed_add(&mut self, url: &str) -> bool {
        match self.feeds.add(url) {
            Ok(id) => {
                self.feeds.save_subs();
                let jobs = self.feeds.start_one(id, unix_now());
                if jobs.is_empty() {
                    self.toast("Feed adicionado. Ele será lido na próxima atualização.");
                } else {
                    self.spawn_round(jobs);
                }
            }
            Err(message) => self.toast(message),
        }
        self.push_feeds();
        true
    }

    /// Downloads on a worker thread (the network is slow); the result comes back as an event.
    fn spawn_round(&self, jobs: Vec<feeds::Job>) {
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let results = feeds::run_round(&jobs);
            let _ = proxy.send_event(UserEvent::FeedsFetched(results));
        });
    }

    /// The periodic check, on the hibernate tick: only feeds that are due are read.
    pub(crate) fn feeds_tick(&mut self) {
        self.ensure_feeds_loaded();
        if !self.feeds.has_subs() {
            return;
        }
        let jobs = self.feeds.start_round(unix_now(), false);
        if !jobs.is_empty() {
            self.spawn_round(jobs);
        }
    }

    pub(crate) fn feeds_fetched(&mut self, results: Vec<feeds::Fetched>) {
        let messages = self.feeds.apply(results, unix_now());
        self.feeds.save_subs();
        self.feeds.save_items();
        self.push_feeds();
        for message in messages {
            self.toast(&message);
        }
    }

    pub(crate) fn feed_candidates(&mut self, _page: &str, json: &str) {
        self.ensure_feeds_loaded();
        let found = feeds::candidates(json);
        let payload = self.feeds.candidates_json(&found);
        if let Some(ui) = &self.ui {
            let _ = ui.evaluate_script(&format!("window.godri && window.godri.onFeedCandidates && window.godri.onFeedCandidates({payload})"));
        }
    }

    fn push_feeds(&self) -> bool {
        let json = self.feeds.json(unix_now());
        if let Some(ui) = &self.ui {
            let _ = ui.evaluate_script(&format!("window.godri && window.godri.onFeeds && window.godri.onFeeds({json})"));
        }
        true
    }
}
