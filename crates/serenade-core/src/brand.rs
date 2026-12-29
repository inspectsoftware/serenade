use crate::version::REHEARSED;

/// A rehearsal has its own folders and entries, so it never touches a real copy.
pub const NAME: &str = match REHEARSED {
    Some(_) => "Serenade Rehearsal",
    None => "Serenade",
};
pub const APP_USER_MODEL_ID: &str = match REHEARSED {
    Some(_) => "Serenade.Rehearsal",
    None => "Serenade.Player",
};
/// The public number of this app at Discord.
pub const DISCORD_APPLICATION: &str = "1587459043163901964";
/// Where people who see the status of a friend can get to know this app.
pub const INVITATION: &str = "https://discord.gg/4AfG2uAczM";
pub const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
