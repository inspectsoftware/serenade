use std::env;

use serenade_net::Net;
use serenade_services::{Keys, Updates};
use serenade_store::Folders;

/// The address of `xtask serve-update`, such as 127.0.0.1:5000.
const SERVER_VARIABLE: &str = "SERENADE_UPDATE_FROM";
/// The public key that signed what it serves.
const KEY_VARIABLE: &str = "SERENADE_UPDATE_KEY";

/// Takes updates from a server on this PC, to rehearse a release before it is one.
pub fn updates_from_this_pc(folders: &Folders) -> Updates {
    let server = env::var(SERVER_VARIABLE).ok();
    let server = server.and_then(|server| server.parse().ok());
    let net = server.map_or_else(Net::new, Net::with_stand_in);
    let net = net.expect("Windows has a network part");
    Updates::new(net, folders.updates(), keys())
}

pub fn keys() -> Keys {
    let key = env::var(KEY_VARIABLE).unwrap_or_default();
    let keys = Keys::read("", &format!("untrusted comment: rehearsal\n{key}"), "");
    keys.unwrap_or_default()
}
