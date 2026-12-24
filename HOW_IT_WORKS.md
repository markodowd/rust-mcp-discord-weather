# How it works

You ask an MCP client, such as Claude Code, to send the weather somewhere to Discord. The client calls this server's one tool, which gets the weather from Open-Meteo and posts it to a Discord webhook.

```mermaid
sequenceDiagram
    actor User
    participant Client as MCP client
    participant Server as mcp-weather-discord
    participant API as Open-Meteo API
    participant Discord as Discord webhook

    User->>Client: "Send the weather in Dublin to Discord"
    Client->>Server: tools/call send_weather_to_discord (stdin)
    Server->>API: GET /v1/forecast
    API-->>Server: Temperature and wind speed (JSON)
    Server->>Discord: POST message (JSON)
    Discord-->>Server: 2xx
    Server-->>Client: Success result (stdout)
    Client-->>User: Confirms the message was posted
```

## 1. Startup

The MCP client starts the server as a child process. Before accepting requests, the server:

1. Loads the nearest `.env` at or above the binary's folder, using `dotenvy`. Variables that are already set take precedence.
2. Reads `DISCORD_WEBHOOK_URL` and `RUST_LOG` into a `Settings` struct, using `config`. It exits with an error if the webhook URL is missing.
3. Starts the MCP service over `stdio`, using `rmcp`.

## 2. MCP client to server

The client and server exchange JSON-RPC messages: requests arrive on `stdin` and responses leave on `stdout`. Logs go to `stderr` so they cannot corrupt the responses.

The client first asks which tools exist. It gets back `send_weather_to_discord`, with a description and a schema for its arguments. The model uses these to decide when to call the tool and what to pass.

The server does not look up place names. The model turns "Dublin" into coordinates and sends a call like this:

```json
{
  "name": "send_weather_to_discord",
  "arguments": {
    "latitude": 53.3498,
    "longitude": -6.2603,
    "location_name": "Dublin",
    "language": "en"
  }
}
```

`location_name` is optional and only used as a label in the message.

`language` is optional too: `en` (the default) or `pt`. The server never sees your conversation, so it cannot detect the language itself. The argument's description tells the model to match the language you are writing in.

## 3. Server to Open-Meteo

The server requests the current temperature and wind speed. No API key is needed.

```text
GET https://api.open-meteo.com/v1/forecast?latitude=53.3498&longitude=-6.2603&current=temperature_2m,wind_speed_10m
```

These are the parts of the response it uses:

```json
{
  "current_units": { "temperature_2m": "°C", "wind_speed_10m": "km/h" },
  "current": { "temperature_2m": 13.9, "wind_speed_10m": 18.0 }
}
```

## 4. Server to Discord

The server formats those values into one line in the requested language and posts it to the webhook URL:

```json
{
  "content": "**Current weather for Dublin**: 13.9°C, wind 18 km/h",
  "allowed_mentions": { "parse": [] }
}
```

The webhook URL identifies the channel and authorizes the post, so no bot or login is involved. The empty `allowed_mentions` list stops a location name like `@everyone` from notifying people.

## 5. Result back to the client

If Discord accepts the message, the tool returns the text it posted. If either service cannot be reached or rejects the request, the tool returns an error with the details, which the model can explain to you. If the weather request fails, nothing is posted.

Each HTTP request times out after 15 seconds. The webhook URL is removed from request errors because anyone who has it can post to the channel.

## Where to find it in the code

| Part | Location |
| --- | --- |
| Loading `.env` and settings | `src/settings.rs` |
| Startup and logging | `main` and `run` in `src/main.rs` |
| Tool definition and result | `send_weather_to_discord` in `src/main.rs` |
| Open-Meteo request | `fetch_weather` in `src/main.rs` |
| Message text | `format_message` in `src/main.rs` |
| Discord request | `post_to_discord` in `src/main.rs` |
