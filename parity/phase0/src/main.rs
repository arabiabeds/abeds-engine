//! The database experiments of phase 0. Run it only against a scratch database: see README.md.

mod credit;
mod pooler;

use std::process::ExitCode;

use laravel::Application;

fn main() -> ExitCode {
    Application::configure()
        .with_migrations(abeds_db::migrations())
        .with_schema(abeds_db::schema())
        .with_commands(|commands, _config| {
            commands.add::<credit::Load>();
            commands.add::<pooler::Check>();
            commands.add::<pooler::LostReply>();
        })
        .run()
}
