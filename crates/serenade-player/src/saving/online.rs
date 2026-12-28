use std::sync::Arc;

use serenade_core::{
    catalogue::{Cover, Listing, PageLink},
    provider::ResolveError,
};
use serenade_innertube::{Tube, covers};
use serenade_services::Accounts;
use serenade_store::CoverStore;

use super::Shelves;

pub struct OnlineShelves {
    pub tube: Arc<Tube>,
    pub accounts: Accounts,
    pub covers: Arc<CoverStore>,
}

impl Shelves for OnlineShelves {
    fn channel(&self) -> Option<String> {
        self.accounts.listening_channel()
    }

    async fn listing(&self, page: &PageLink) -> Result<Listing, ResolveError> {
        Ok(self.tube.whole_list(page).await?)
    }

    async fn keep_cover(&self, cover: &Cover) {
        let kept = covers::save(self.tube.net(), &self.covers, cover).await;
        if let Err(error) = kept {
            tracing::warn!(%error, "the cover of a saved song is missing");
        }
    }

    async fn keep_only_covers(&self, needed: Vec<Cover>) {
        covers::keep_only(&self.covers, needed).await;
    }
}
