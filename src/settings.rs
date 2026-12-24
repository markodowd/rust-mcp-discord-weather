//! Loads the configuration: `dotenvy` copies `.env` into the environment, then `config` reads the
//! environment into the `Settings` struct.

use config::{Config, Environment};
use serde::Deserialize;

/// Runtime settings, read from environment variables of the same name in upper case.
#[derive(Deserialize)]
pub struct Settings {
    // An empty default lets `load` report a missing URL with a clearer message than `config` would.
    #[serde(default)]
    pub discord_webhook_url: String,
    // Log level or filter. `load` sets the default to "info".
    pub rust_log: String,
}

impl Settings {
    /// Loads `.env` into the environment, then builds the settings from it.
    ///
    /// This changes the process environment, so call it before starting any threads.
    pub fn load() -> Result<Self, String> {
        // This must come first, so that the values from `.env` are there for `config` to read.
        load_dotenv()?;

        // The prefixes keep unrelated environment variables out of the configuration.
        let mut settings: Self = Config::builder()
            // Defaults have the lowest priority; the sources added below override them.
            .set_default("rust_log", "info")
            .and_then(|builder| {
                builder
                    .add_source(environment("DISCORD"))
                    .add_source(environment("RUST"))
                    .build()
            })
            // Convert the collected values into the `Settings` struct.
            .and_then(Config::try_deserialize)
            .map_err(|e| format!("invalid configuration: {e}"))?;

        // Remove stray spaces, then treat a blank URL the same as a missing one.
        settings.discord_webhook_url = settings.discord_webhook_url.trim().to_owned();
        if settings.discord_webhook_url.is_empty() {
            return Err("DISCORD_WEBHOOK_URL must be set in .env or the environment".to_owned());
        }
        Ok(settings)
    }
}

// Creates a source for the environment variables that start with `prefix` and an underscore.
//
// `keep_prefix` keeps the full name, so `DISCORD_WEBHOOK_URL` matches the field
// `discord_webhook_url`. `ignore_empty` treats an empty variable as if it were not set.
fn environment(prefix: &str) -> Environment {
    Environment::with_prefix(prefix)
        .keep_prefix(true)
        .ignore_empty(true)
}

/// Loads the nearest `.env` at or above the executable's folder, if there is one.
///
/// MCP clients choose the working directory, so searching from there could miss the file or pick up
/// another project's. Variables that are already set take precedence.
fn load_dotenv() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("could not locate executable: {e}"))?;
    // Check each folder from the binary's upward. `skip(1)` skips the path of the binary itself. With the
    // default build location, this reaches the `.env` in the repository root.
    let Some(path) = exe
        .ancestors()
        .skip(1)
        .map(|dir| dir.join(".env"))
        .find(|path| path.is_file())
    else {
        // No `.env` is fine: the variables may be set by the MCP client instead.
        return Ok(());
    };
    // `from_path` does not replace variables that already exist.
    dotenvy::from_path(&path).map_err(|e| match e {
        // The parser's own message quotes the line, which may hold the webhook URL.
        dotenvy::Error::LineParse(..) => format!("{} contains an invalid line", path.display()),
        e => format!("could not read {}: {e}", path.display()),
    })
}
