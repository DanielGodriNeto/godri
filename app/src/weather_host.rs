//! The browser side of the weather widget: the command from the start page, the worker fetch
//! over `pinned_get`, and the `onWeather` answer. Rules and parsing live in `weather`.

use crate::commands::UiCommand;
use crate::{unix_now, weather, Browser, UserEvent};

impl Browser {
    /// Handles the weather command. True when the command was `weather_get`.
    pub(crate) fn weather_command(&mut self, cmd: &UiCommand) -> bool {
        if !matches!(cmd, UiCommand::WeatherGet) {
            return false;
        }
        self.weather_get();
        true
    }

    fn weather_get(&mut self) {
        match self.weather.begin(&self.model.settings, unix_now()) {
            weather::Start::Off => self.reply_weather(&weather::off_json()),
            weather::Start::Cached(data) => match weather::configured_city(&self.model.settings) {
                Some(city) => self.reply_weather(&weather::ok_json(&city, &data)),
                None => self.reply_weather(&weather::off_json()),
            },
            weather::Start::Wait => {}
            weather::Start::Fetch(city) => {
                let proxy = self.proxy.clone();
                std::thread::spawn(move || {
                    let result = weather::fetch(&weather::PinnedTransport, &city);
                    let _ = proxy.send_event(UserEvent::WeatherFetched(city, result));
                });
            }
        }
    }

    pub(crate) fn weather_fetched(&mut self, city: &str, result: Result<weather::Weather, weather::WeatherError>) {
        self.weather.finish(city, &result, unix_now());
        match result {
            Ok(data) => self.reply_weather(&weather::ok_json(city, &data)),
            Err(error) => self.reply_weather(&weather::error_json(city, error)),
        }
    }

    fn reply_weather(&self, json: &str) {
        if let Some(ui) = &self.ui {
            let _ = ui.evaluate_script(&format!(
                "window.godri && window.godri.onWeather && window.godri.onWeather({json})"
            ));
        }
    }
}
