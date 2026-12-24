use config::{Config, Environment};
use serde::Deserialize;

/// Runtime settings, read from environment variables of the same name in upper case.
#[derive(Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub discord_webhook_url: String,
    pub rust_log: String,
}

impl Settings {
    /// Loads `.env` into the environment, then builds the settings from it.
    ///
    /// This changes the process environment, so call it before starting any threads.
    pub fn load() -> Result<Self, String> {
        load_dotenv()?;

        // The prefixes keep unrelated environment variables out of the configuration.
        let mut settings: Self = Config::builder()
            .set_default("rust_log", "info")
            .and_then(|builder| {
                builder
                    .add_source(environment("DISCORD"))
                    .add_source(environment("RUST"))
                    .build()
            })
            .and_then(Config::try_deserialize)
            .map_err(|e| format!("invalid configuration: {e}"))?;

        settings.discord_webhook_url = settings.discord_webhook_url.trim().to_owned();
        if settings.discord_webhook_url.is_empty() {
            return Err("DISCORD_WEBHOOK_URL must be set in .env or the environment".to_owned());
        }
        Ok(settings)
    }
}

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
    let Some(path) = exe
        .ancestors()
        .skip(1)
        .map(|dir| dir.join(".env"))
        .find(|path| path.is_file())
    else {
        return Ok(());
    };
    dotenvy::from_path(&path).map_err(|e| match e {
        // The parser's own message quotes the line, which may hold the webhook URL.
        dotenvy::Error::LineParse(..) => format!("{} contains an invalid line", path.display()),
        e => format!("could not read {}: {e}", path.display()),
    })
}
