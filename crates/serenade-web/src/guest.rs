use std::{fs, path::PathBuf};

use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Environment;

use crate::environment::{self, OpenError};

const PLAYS_WHILE_HIDDEN: &str = "--autoplay-policy=no-user-gesture-required \
    --disable-background-timer-throttling \
    --disable-renderer-backgrounding \
    --disable-backgrounding-occluded-windows";

pub struct Guest {
    folder: PathBuf,
    environment: Option<ICoreWebView2Environment>,
}

impl Guest {
    pub fn new(data: &std::path::Path) -> Self {
        Self {
            folder: data.join("web").join("guest"),
            environment: None,
        }
    }

    pub fn environment(&mut self) -> Result<ICoreWebView2Environment, OpenError> {
        if let Some(environment) = &self.environment {
            return Ok(environment.clone());
        }
        fs::create_dir_all(&self.folder).map_err(OpenError::Profile)?;
        let created = environment::create(&self.folder, PLAYS_WHILE_HIDDEN)?;
        Ok(self.environment.insert(created).clone())
    }
}
