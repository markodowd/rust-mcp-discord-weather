# mcp-weather-discord

A small [MCP](https://modelcontextprotocol.io) server, written in Rust, that fetches the current weather from [Open-Meteo](https://open-meteo.com) and posts a summary to a Discord channel through a webhook. It communicates over `stdio`.

Example message:

> **Current weather for Brasília**: 30.9°C, wind 6.1 km/h

## Requirements

- A recent stable [Rust toolchain](https://rustup.rs) and a C compiler (used to build the TLS dependency)
- A Discord webhook URL
- Node.js 22+, only if you want to test with MCP Inspector

Open-Meteo does not need an API key.

## Setup

### 1. Create a Discord webhook

In Discord, open **Edit Channel → Integrations → Webhooks → New Webhook**, then choose **Copy Webhook URL**. You need the Manage Webhooks permission.

Treat the URL like a password: anyone who has it can post to the channel. Do not commit it.

### 2. Build

```bash
git clone https://github.com/markodowd/rust-mcp-discord-weather.git
cd rust-mcp-discord-weather
cargo build --release
```

The binary is written to `target/release/mcp-weather-discord`.

## Register with an MCP client

### Claude Code

From the repository folder:

```bash
claude mcp add --scope user weather-discord -e DISCORD_WEBHOOK_URL="<url>" -- "$PWD/target/release/mcp-weather-discord"
```

`--scope user` makes the server available in every folder. Leave it out to register it for the current folder only.

Start a new session, run `/mcp` to check that `weather-discord` is connected, then ask something like "Send the current weather in Brasília to Discord."

### Other clients

Many clients accept a JSON configuration like this one. Use the absolute path to the binary:

```json
{
  "mcpServers": {
    "weather-discord": {
      "command": "/absolute/path/to/target/release/mcp-weather-discord",
      "env": {
        "DISCORD_WEBHOOK_URL": "<url>"
      }
    }
  }
}
```

Set the webhook URL in the client's configuration, because clients may not pass on variables exported in your shell.

## Tool

`send_weather_to_discord` posts the current temperature and wind speed.

| Argument | Type | Required | Description |
| --- | --- | --- | --- |
| `latitude` | number | yes | Decimal degrees, -90 to 90 |
| `longitude` | number | yes | Decimal degrees, -180 to 180 |
| `location_name` | string | no | Name shown in the message; defaults to the coordinates |

If Open-Meteo or Discord rejects a request, the tool returns an error with the details. Mentions such as `@everyone` are disabled in posted messages.

## Configuration

| Variable | Required | Description |
| --- | --- | --- |
| `DISCORD_WEBHOOK_URL` | yes | Webhook to post to; the server exits if it is missing |
| `RUST_LOG` | no | Log filter, `info` by default; logs go to `stderr` |

## Test with MCP Inspector

```bash
npx @modelcontextprotocol/inspector -e DISCORD_WEBHOOK_URL="<url>" ./target/release/mcp-weather-discord
```

Calling the tool from the Inspector posts a real message to your channel.
