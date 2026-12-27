//! The long jobs beside the server: what the mapping workbench says about them, and what they say about themselves.

use jiff::SignedDuration;
use laravel::config::Section;

#[derive(Clone, Debug, Section)]
pub struct BatchRuns {
    /// How long a job may go without a sign of life before it counts as dead, such as `1h` or `90m`.
    #[env("RUN_BROKEN_AFTER", default = SignedDuration::from_hours(1))]
    pub broken_after: SignedDuration,

    /// The image in the command that starts a job again.
    #[env("RUN_RERUN_IMAGE", default = "interfaces-abeds-oshbpb-abeds-partners:latest")]
    pub image: String,

    /// The file with the server's settings in that command, on the host. Empty leaves it out.
    #[env(
        "RUN_RERUN_ENV_FILE",
        default = "/etc/dokploy/compose/interfaces-abeds-oshbpb/code/.env"
    )]
    pub env_file: String,
}

/// Where this process runs. A long job writes it down, so that somebody finds it.
#[derive(Clone, Debug, Section)]
pub struct Host {
    /// The machine. A container does not know it by itself.
    #[env("HOST_HOSTNAME", default = "")]
    pub name: String,

    /// The container, as Docker tells it.
    #[env("HOSTNAME", default = "")]
    pub container: String,

    #[env("ABEDS_IMAGE", default = "")]
    pub image: String,
}
