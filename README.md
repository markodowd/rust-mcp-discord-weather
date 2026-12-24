# mcp-weather-discord

A small [MCP](https://modelcontextprotocol.io) server, written in Rust, that fetches the current weather from [Open-Meteo](https://open-meteo.com) and posts a summary to a Discord channel through a webhook. It communicates over `stdio`.

Example message:

> **Current weather for Brasília**: 30.9°C, wind 6.1 km/h

Messages are in English by default. If you ask in Portuguese, the model can request a Portuguese message instead:

> **Tempo atual em Brasília**: 30,9°C, vento 6,1 km/h

See [How it works](HOW_IT_WORKS.md) for the full flow from MCP client to Discord.

## Requirements

- A recent stable [Rust toolchain](https://rustup.rs) and a C compiler (used to build the TLS dependency)
- A Discord webhook URL
- Node.js 22+, only if you want to test with MCP Inspector

Open-Meteo does not need an API key.

## Setup

### 1. Create a Discord webhook

In Discord, open **Edit Channel → Integrations → Webhooks → New Webhook**, then choose **Copy Webhook URL**. You need the Manage Webhooks permission.

Treat the URL like a password: anyone who has it can post to the channel.

### 2. Clone and configure

```bash
git clone https://github.com/markodowd/rust-mcp-discord-weather.git
cd rust-mcp-discord-weather
cp .env.example .env
```

Edit `.env` and set your webhook URL:

```dotenv
DISCORD_WEBHOOK_URL="https://discord.com/api/webhooks/<id>/<token>"
```

`.env` is ignored by git, so the URL is not committed.

### 3. Build

```bash
cargo build --release
```

The binary is written to `target/release/mcp-weather-discord`.

## Register with an MCP client

### Claude Code

From the repository folder:

```bash
claude mcp add --scope user weather-discord -- "$PWD/target/release/mcp-weather-discord"
```

`--scope user` makes the server available in every folder. Leave it out to register it for the current folder only.

Start a new session, run `/mcp` to check that `weather-discord` is connected, then ask something like "Send the current weather in Brasília to Discord."

### Other clients

Many clients accept a JSON configuration like this one. Use the absolute path to the binary:

```json
{
  "mcpServers": {
    "weather-discord": {
      "command": "/absolute/path/to/target/release/mcp-weather-discord"
    }
  }
}
```

The webhook URL comes from `.env`, so it does not need to be in the client's configuration.

## Tool

`send_weather_to_discord` posts the current temperature and wind speed.

| Argument | Type | Required | Description |
| --- | --- | --- | --- |
| `latitude` | number | yes | Decimal degrees, -90 to 90 |
| `longitude` | number | yes | Decimal degrees, -180 to 180 |
| `location_name` | string | no | Name shown in the message; defaults to the coordinates |
| `language` | string | no | `en` (default) or `pt`; the model is told to match the language you write in |

If Open-Meteo or Discord rejects a request, the tool returns an error with the details. Mentions such as `@everyone` are disabled in posted messages.

## Configuration

Set these in `.env` or as environment variables. At startup, [`dotenvy`](https://crates.io/crates/dotenvy) loads `.env` into the environment and [`config`](https://crates.io/crates/config) reads the values into the `Settings` struct in `src/settings.rs`. Environment variables take precedence, including any set in the MCP client's configuration.

The server uses the nearest `.env` at or above the folder containing the binary, whichever folder the client starts it from. With the default build location, that is the one in the repository root. If you move the binary elsewhere, put a `.env` next to it. Restart the server after changing the file.

| Variable | Required | Description |
| --- | --- | --- |
| `DISCORD_WEBHOOK_URL` | yes | Webhook to post to; the server exits if it is missing |
| `RUST_LOG` | no | Log filter, `info` by default; logs go to `stderr` |

## Test with MCP Inspector

```bash
npx @modelcontextprotocol/inspector ./target/release/mcp-weather-discord
```

Calling the tool from the Inspector posts a real message to your channel.
