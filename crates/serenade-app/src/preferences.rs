use std::time::Duration;

use gpui_kit::{Context, Task};
use serenade_core::settings::Settings;
use serenade_store::SettingsFile;

const BEFORE_SAVING: Duration = Duration::from_millis(300);

pub struct Preferences {
    settings: Settings,
    file: SettingsFile,
    saving: Option<Task<()>>,
}

impl Preferences {
    pub fn new(file: SettingsFile) -> Self {
        Self {
            settings: file.settings(),
            file,
            saving: None,
        }
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn change(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Settings)) {
        let before = self.settings.clone();
        change(&mut self.settings);
        if self.settings == before {
            return;
        }
        cx.notify();
        self.saving = Some(cx.spawn(async move |preferences, cx| {
            cx.background_executor().timer(BEFORE_SAVING).await;
            let _ = preferences.update(cx, |preferences, _| preferences.save_now());
        }));
    }

    pub fn save_now(&mut self) {
        if self.saving.take().is_none() {
            return;
        }
        if let Err(error) = self.file.save(&self.settings) {
            tracing::warn!(%error, "the settings were not saved");
        }
    }
}
