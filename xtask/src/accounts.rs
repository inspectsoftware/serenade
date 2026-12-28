use std::sync::Arc;

use serenade_core::account::Tier;
use serenade_innertube::{SolverKeeper, Tube};
use serenade_net::Net;
use serenade_services::{Account, Accounts};
use serenade_store::{Folders, Secrets, Store};

use crate::Failure;

pub async fn open(
    net: &Net,
    tube: &Arc<Tube>,
    store: &Store,
    folders: &Folders,
) -> Result<(Accounts, Arc<SolverKeeper>), Failure> {
    let solver = Arc::new(SolverKeeper::new(net.clone(), folders.solver()));
    let secrets = Secrets::new(folders.secrets());
    let (accounts, _) =
        Accounts::open(tube.clone(), store.clone(), secrets, solver.clone()).await?;
    Ok((accounts, solver))
}

/// Says nothing that names the person.
pub fn describe(account: &Account) -> String {
    let tier = match account.tier {
        Tier::Premium => "Premium",
        Tier::Free => "free",
    };
    let channel = match account.channel.page_id {
        Some(_) => "brand channel",
        None => "main channel",
    };
    let state = if account.is_over { ", has ended" } else { "" };
    let (id, login) = (account.id.0, account.login.0);
    format!("account {id} of sign-in {login}: {tier}, {channel}{state}")
}
