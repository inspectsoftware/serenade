# Local connection

Serenade can tell programs on your PC what plays, and let them control it: OBS, a Stream Deck, a script. It is off until you turn on **Settings → Connections → Local connection**.

- It listens on `127.0.0.1` only, on port `26538` unless you choose another one. Other devices in your network can't reach it.
- Every request needs the token from Settings. "New token" shuts out everything that uses the old one.
- Requests from websites are refused, even with the token.

## Overlay for OBS

1. In Settings, press **Copy link** beside "Overlay for OBS".
2. In OBS, add a **Browser** source, paste the link, and set the size to 480 × 150.

The overlay uses the colours of your Serenade theme. It disappears while nothing plays and in private mode. The link contains the token, so don't show it on stream.

To change how it looks, put your own rules into the "Custom CSS" of the browser source. The parts are `#card`, `#cover`, `#title`, `#artists`, `#line`, `#track`, `#heard` and `#left`.

## Requests

The address is `http://127.0.0.1:26538`. Send the token as a header, or as `?token=` where you can't set headers:

```
Authorization: Bearer <token>
```

| Request | Answer |
|---|---|
| `GET /v1/state` | What plays, see below |
| `GET /v1/queue` | `{"songs": [...]}`, the next 50 songs |
| `GET /v1/cover` | The cover as a PNG picture, 300 × 300, or 404 |
| `POST /v1/command` | Does something, see below |
| `GET /v1/events` | A WebSocket that sends the state at once and after every change |
| `GET /overlay` | The overlay page |

### State

```json
{
  "private": false,
  "playing": true,
  "song": {
    "id": "gAjR4_CbPpQ",
    "title": "Song",
    "artists": ["Band", "Guest"],
    "album": "Album",
    "duration": 200.0,
    "link": "https://music.youtube.com/watch?v=gAjR4_CbPpQ",
    "cover": "/v1/cover?song=gAjR4_CbPpQ"
  },
  "position": 12.345,
  "duration": 200.4,
  "rate": 1.0,
  "volume": 80,
  "muted": false,
  "liked": true,
  "colours": { "background": "#17100f", "text": "#f6ecea", "accent": "#ff5a4f" }
}
```

- `song` is `null` when the queue is empty. `album`, `cover` and both durations can be `null`.
- Times are in seconds. `position` is right at the moment of the answer, and moves on by `rate` seconds each second. `rate` is `0` while the music is paused.
- The WebSocket does not send a message for every second. It does after a jump, a pause or a new speed, so count on from `position` yourself.
- In private mode the state is only `{"private": true, "playing": true}`. The queue is empty and there is no cover.

### Commands

```
curl -X POST "http://127.0.0.1:26538/v1/command" -H "Authorization: Bearer <token>" -d "{\"do\": \"next\"}"
```

| `do` | `value` |
|---|---|
| `play`, `pause`, `toggle`, `next`, `previous` | none |
| `seek` | The new position in seconds |
| `volume` | 0 to 100 |
| `like` | `true` or `false`, or none to turn it around |

The answer is `204` when Serenade has taken the command.

### Refusals

| Status | Reason |
|---|---|
| `400` | Unknown command, or a value that does not fit |
| `401` | No token, or a wrong one |
| `403` | The `Host` is not `127.0.0.1` or `localhost` with the port, or the `Origin` is a website |
| `413` | More than 4 KB were sent |
| `503` | 16 programs already watch the events |

A program that watches the events and does not read them for 5 seconds is disconnected.
