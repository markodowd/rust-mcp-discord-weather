//! An MCP server with one tool: fetch the current weather and post it to Discord.
//!
//! The path of a request through this file:
//!
//! 1. `main` loads the settings and `run` starts the server.
//! 2. The MCP client calls `send_weather_to_discord`.
//! 3. `fetch_weather` gets the weather from Open-Meteo.
//! 4. `format_message` turns it into one line of text.
//! 5. `post_to_discord` sends that line to the webhook.
//! 6. The tool returns a success or error result to the client.
//!
//! `rmcp` handles the MCP protocol itself: the handshake, the JSON-RPC messages and the transport.

// Includes `src/settings.rs`, which loads the configuration.
mod settings;

use std::time::Duration;

// `rmcp` is the Rust SDK for MCP.
// - `ServerHandler` is the trait that makes a type an MCP server; `ServiceExt` adds `.serve()`.
// - `ToolRouter` maps tool names to functions; `Parameters` extracts a tool's arguments.
// - The `model` types mirror the messages in the MCP specification.
// - `tool`, `tool_handler` and `tool_router` are macros that generate the wiring.
use rmcp::{
    ServerHandler, ServiceExt,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig},
    tool, tool_handler, tool_router,
};
// `serde` converts between Rust types and JSON; `json!` builds a JSON value inline.
use serde::{Deserialize, Serialize};
use serde_json::json;
// Decides which log messages are shown, based on `RUST_LOG`.
use tracing_subscriber::EnvFilter;

use settings::Settings;

// Public weather API. It needs no key and is the same for everyone, so it is not a setting.
const OPEN_METEO_URL: &str = "https://api.open-meteo.com/v1/forecast";

// The arguments of the tool, filled in by the model.
//
// `Deserialize` parses the incoming JSON. `JsonSchema` generates the schema that clients receive
// from `tools/list`.
//
// The `///` comments on the fields are not just documentation: they become the descriptions in that
// schema, so the model reads them. Changing them can change how the model uses the tool. Plain `//`
// comments like this one stay in the source.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct WeatherArgs {
    /// Latitude in decimal degrees (-90 to 90)
    latitude: f64,
    /// Longitude in decimal degrees (-180 to 180)
    longitude: f64,
    /// Display name for the location; coordinates are shown when omitted
    // `default` makes the field optional: a missing name becomes an empty string.
    #[serde(default)]
    location_name: String,
    /// Language of the posted message. Match the language the user is writing in, or use "en" if it
    /// is not supported
    // The server never sees the conversation, so the model has to choose the language.
    #[serde(default)]
    language: Language,
}

// The languages a message can be written in.
//
// `rename_all` makes the JSON values "en" and "pt". `Serialize` is needed so that the default value
// can be written into the schema.
// Inlined and without per-variant docs so the schema stays a plain string enum.
#[derive(Debug, Default, Clone, Copy, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
#[schemars(inline)]
enum Language {
    // Used when the model does not send a language.
    #[default]
    En,
    Pt,
}

// The parts of Open-Meteo's JSON response that are used here. `serde` matches fields by name and
// ignores everything else in the response.
#[derive(Debug, Deserialize)]
struct WeatherResponse {
    current: CurrentWeather,
    current_units: CurrentUnits,
}

// The measured values. The field names are the ones Open-Meteo uses; "2m" and "10m" are heights.
#[derive(Debug, Deserialize)]
struct CurrentWeather {
    temperature_2m: f64,
    wind_speed_10m: f64,
}

// The unit of each value, such as "°C" and "km/h".
#[derive(Debug, Deserialize)]
struct CurrentUnits {
    temperature_2m: String,
    wind_speed_10m: String,
}

// The server and everything it needs to handle a call.
#[derive(Clone)]
struct WeatherDiscordServer {
    // Looks up the function for a tool name.
    tool_router: ToolRouter<Self>,
    // Shared by all requests so that connections can be reused.
    http: reqwest::Client,
    // Secret: anyone who has this URL can post to the channel.
    webhook_url: String,
}

// `#[tool_router]` collects every `#[tool]` function in this block into a generated
// `Self::tool_router()` function.
#[tool_router]
impl WeatherDiscordServer {
    // Creates the server. It fails only if the HTTP client cannot be set up.
    fn new(webhook_url: String) -> reqwest::Result<Self> {
        Ok(Self {
            tool_router: Self::tool_router(),
            http: reqwest::Client::builder()
                // Give up on a request after 15 seconds so that a tool call cannot hang forever.
                .timeout(Duration::from_secs(15))
                .build()?,
            webhook_url,
        })
    }

    // The MCP tool. `#[tool]` registers the function under its own name, and the model uses the
    // description to decide when to call it.
    //
    // `Parameters(args)` holds the arguments, already parsed. If they do not match `WeatherArgs`, `rmcp`
    // returns an error and this function never runs.
    #[tool(
        description = "Fetch the current weather for a pair of coordinates and post a summary to the configured Discord channel"
    )]
    async fn send_weather_to_discord(
        &self,
        Parameters(args): Parameters<WeatherArgs>,
    ) -> CallToolResult {
        match self.fetch_and_post(&args).await {
            // The returned text goes back to the model, so it can tell the user what was posted.
            Ok(message) => {
                tracing::info!("weather posted to Discord");
                CallToolResult::success(vec![ContentBlock::text(format!(
                    "Posted to Discord: {message}"
                ))])
            }
            // Failures are returned as a tool result marked as an error, not as a crash. The model can
            // read the reason and explain it or try again.
            Err(error) => {
                tracing::error!("{error}");
                CallToolResult::error(vec![ContentBlock::text(error)])
            }
        }
    }

    // Runs the three steps in order. Each `?` stops at the first error, so nothing is posted if the
    // weather request fails.
    async fn fetch_and_post(&self, args: &WeatherArgs) -> Result<String, String> {
        let weather = self.fetch_weather(args.latitude, args.longitude).await?;
        let message = format_message(args, &weather);
        self.post_to_discord(&message).await?;
        Ok(message)
    }

    // Asks Open-Meteo for the current temperature and wind speed at the coordinates.
    async fn fetch_weather(
        &self,
        latitude: f64,
        longitude: f64,
    ) -> Result<WeatherResponse, String> {
        let url = format!(
            "{OPEN_METEO_URL}?latitude={latitude}&longitude={longitude}&current=temperature_2m,wind_speed_10m"
        );
        // `send` fails only if no response arrives, for example when the network is down. A response
        // with an error status is handled by `ensure_success` below.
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

    // Posts the message to the Discord webhook. The URL identifies the channel and authorizes the
    // post, so no bot or login is needed.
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

// Makes the struct an MCP server. `#[tool_handler]` generates the `tools/list` and `tools/call`
// handlers, which use the router. Only `get_info` is written by hand.
#[tool_handler(router = self.tool_router)]
impl ServerHandler for WeatherDiscordServer {
    // Describes the server to the client during the `initialize` handshake: what it supports (only
    // tools), its name and version, and a short instruction for the model.
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(
                // `env!` reads these from `Cargo.toml` at compile time.
                env!("CARGO_PKG_NAME"),
                env!("CARGO_PKG_VERSION"),
            ))
            .with_instructions("Posts current weather from Open-Meteo to a Discord channel.")
    }
}

// Passes a 2xx response through. Any other status becomes an error that includes the response body,
// because that is where both services explain what was wrong.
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
    // `reqwest` puts the URL in its error text, so remove it before formatting anything.
    let error = error.without_url();
    let mut text = format!("{context}: {error}");
    // Follow the chain of causes, because the outer error alone is often vague.
    let mut source = std::error::Error::source(&error);
    while let Some(cause) = source {
        text.push_str(&format!(": {cause}"));
        source = cause.source();
    }
    text
}

// Builds the one-line Discord message. The `**` marks make the first part bold in Discord.
fn format_message(args: &WeatherArgs, weather: &WeatherResponse) -> String {
    // Use the coordinates as the label if there is no name, or only spaces.
    let location = match args.location_name.trim() {
        "" => format!("{}, {}", args.latitude, args.longitude),
        name => name.to_owned(),
    };
    let temperature = weather.current.temperature_2m.to_string();
    let temperature_unit = &weather.current_units.temperature_2m;
    let wind = weather.current.wind_speed_10m.to_string();
    let wind_unit = &weather.current_units.wind_speed_10m;

    // `match` must cover every language, so adding one to the enum without a message here does not
    // compile.
    match args.language {
        Language::En => format!(
            "**Current weather for {location}**: {temperature}{temperature_unit}, wind {wind} {wind_unit}"
        ),
        Language::Pt => {
            // Portuguese uses a decimal comma.
            let temperature = temperature.replace('.', ",");
            let wind = wind.replace('.', ",");
            format!(
                "**Tempo atual em {location}**: {temperature}{temperature_unit}, vento {wind} {wind_unit}"
            )
        }
    }
}

// The entry point. It is a normal function, not an async one, so that the settings are loaded while
// there is still only one thread.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Loading changes the process environment, so do it before the runtime starts any threads.
    let settings = Settings::load().unwrap_or_else(|error| {
        eprintln!("error: {error}");
        std::process::exit(1);
    });
    run(settings)
}

// Starts the server and keeps it running. `#[tokio::main]` creates the async runtime that executes the
// `async` functions.
#[tokio::main]
async fn run(settings: Settings) -> Result<(), Box<dyn std::error::Error>> {
    // stdout carries the JSON-RPC stream, so logs must go to stderr.
    tracing_subscriber::fmt()
        .with_env_filter(
            // Fall back to `info` if `RUST_LOG` is not a valid filter.
            EnvFilter::try_new(&settings.rust_log).unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with_writer(std::io::stderr)
        // No color codes, because MCP clients usually write these logs to a file.
        .with_ansi(false)
        .init();

    // `serve` performs the MCP handshake over stdin and stdout. `waiting` then blocks until the client
    // disconnects.
    WeatherDiscordServer::new(settings.discord_webhook_url)?
        .serve(rmcp::transport::stdio())
        .await?
        .waiting()
        .await?;
    Ok(())
}
