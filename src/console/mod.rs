//! Console commands.

mod batch;
mod database;
mod evidence;
mod matching;
mod partner_keys;
mod session_log;

use laravel::console::Commands;

/// Adds the commands that are structs. Those that are functions are found without it.
pub fn register(commands: &mut Commands) {
    evidence::register(commands);
    matching::register(commands);
}
