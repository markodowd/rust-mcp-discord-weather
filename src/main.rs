use std::time::Duration;

use rmcp::{
    ServerHandler, ServiceExt,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig},
    tool, tool_handler, tool_router,
};
use serde::Deserialize;
use serde_json::json;
use tracing_subscriber::EnvFilter;

const WEBHOOK_ENV: &str = "DISCORD_WEBHOOK_URL";
const OPEN_METEO_URL: &str = "https://api.open-meteo.com/v1/forecast";

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct WeatherArgs {
    /// Latitude in decimal degrees (-90 to 90)
    latitude: f64,
    /// Longitude in decimal degrees (-180 to 180)
    longitude: f64,
    /// Display name for the location; coordinates are shown when omitted
    location_name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct WeatherResponse {
    current: CurrentWeather,
    current_units: CurrentUnits,
}

#[derive(Debug, Deserialize)]
struct CurrentWeather {
    temperature_2m: f64,
    wind_speed_10m: f64,
}

#[derive(Debug, Deserialize)]
struct CurrentUnits {
    temperature_2m: String,
    wind_speed_10m: String,
}

#[derive(Clone)]
struct WeatherDiscordServer {
    tool_router: ToolRouter<Self>,
    http: reqwest::Client,
    webhook_url: String,
}

#[tool_router]
impl WeatherDiscordServer {
    fn new(webhook_url: String) -> reqwest::Result<Self> {
        Ok(Self {
            tool_router: Self::tool_router(),
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(15))
                .build()?,
            webhook_url,
        })
    }

    #[tool(
        description = "Fetch the current weather for a pair of coordinates and post a summary to the configured Discord channel"
    )]
    async fn send_weather_to_discord(
        &self,
        Parameters(args): Parameters<WeatherArgs>,
    ) -> CallToolResult {
        match self.fetch_and_post(&args).await {
            Ok(message) => {
                tracing::info!("weather posted to Discord");
                CallToolResult::success(vec![ContentBlock::text(format!(
                    "Posted to Discord: {message}"
                ))])
            }
            Err(error) => {
                tracing::error!("{error}");
                CallToolResult::error(vec![ContentBlock::text(error)])
            }
        }
    }

    async fn fetch_and_post(&self, args: &WeatherArgs) -> Result<String, String> {
        let weather = self.fetch_weather(args.latitude, args.longitude).await?;
        let message = format_message(args, &weather);
        self.post_to_discord(&message).await?;
        Ok(message)
    }

    async fn fetch_weather(
        &self,
        latitude: f64,
        longitude: f64,
    ) -> Result<WeatherResponse, String> {
        let url = format!(
            "{OPEN_METEO_URL}?latitude={latitude}&longitude={longitude}&current=temperature_2m,wind_speed_10m"
        );
        let response = self
            .http
            .get(url)
            .send()
            .await
            .map_err(|e| describe("Open-Meteo request failed", e))?;
        ensure_success("Open-Meteo", response)
            .await?
            .json()
            .await
            .map_err(|e| describe("Could not parse Open-Meteo response", e))
    }

    async fn post_to_discord(&self, message: &str) -> Result<(), String> {
        let response = self
            .http
            .post(&self.webhook_url)
            // Never let a location name such as "@everyone" ping the channel.
            .json(&json!({ "content": message, "allowed_mentions": { "parse": [] } }))
            .send()
            .await
            .map_err(|e| describe("Discord webhook request failed", e))?;
        ensure_success("Discord webhook", response).await?;
        Ok(())
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for WeatherDiscordServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(
                env!("CARGO_PKG_NAME"),
                env!("CARGO_PKG_VERSION"),
            ))
            .with_instructions("Posts current weather from Open-Meteo to a Discord channel.")
    }
}

async fn ensure_success(
    service: &str,
    response: reqwest::Response,
) -> Result<reqwest::Response, String> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let body = response.text().await.unwrap_or_default();
    Err(format!("{service} returned {status}: {body}"))
}

/// Formats an error and its causes without the request URL, because the webhook URL is a secret.
fn describe(context: &str, error: reqwest::Error) -> String {
    let error = error.without_url();
    let mut text = format!("{context}: {error}");
    let mut source = std::error::Error::source(&error);
    while let Some(cause) = source {
        text.push_str(&format!(": {cause}"));
        source = cause.source();
    }
    text
}

fn format_message(args: &WeatherArgs, weather: &WeatherResponse) -> String {
    let location = match args.location_name.as_deref().map(str::trim) {
        Some(name) if !name.is_empty() => name.to_owned(),
        _ => format!("{}, {}", args.latitude, args.longitude),
    };
    format!(
        "**Current weather for {location}**: {}{}, wind {} {}",
        weather.current.temperature_2m,
        weather.current_units.temperature_2m,
        weather.current.wind_speed_10m,
        weather.current_units.wind_speed_10m,
    )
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

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Loading changes the process environment, so do it before the runtime starts any threads.
    if let Err(error) = load_dotenv() {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
    run()
}

#[tokio::main]
async fn run() -> Result<(), Box<dyn std::error::Error>> {
    // stdout carries the JSON-RPC stream, so logs must go to stderr.
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .init();

    let webhook_url = match std::env::var(WEBHOOK_ENV) {
        Ok(url) if !url.trim().is_empty() => url.trim().to_owned(),
        _ => {
            eprintln!("error: {WEBHOOK_ENV} must be set in .env or the environment");
            std::process::exit(1);
        }
    };

    WeatherDiscordServer::new(webhook_url)?
        .serve(rmcp::transport::stdio())
        .await?
        .waiting()
        .await?;
    Ok(())
}
