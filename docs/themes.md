# Theme files

A theme file changes colours, the font and how round corners are. Save it as `<name>.json` in `%APPDATA%\Serenade\themes`, or in `data\themes` beside a portable copy, and choose it in **Settings → Appearance → Theme file**.

```json
{
  "font": "Segoe UI",
  "corners": 6,
  "dark": {
    "base": "#0b1420",
    "glow1": "#12406b",
    "glow2": "#0e5a5a",
    "accent": "#7cc4ff"
  },
  "light": {
    "base": "#f4f8fb",
    "accent": "#0b5cad"
  }
}
```

Everything is optional. What a file leaves out stays as it is.

| Name | What it changes |
|---|---|
| `font` | A font that is installed on the PC |
| `corners` | How round corners are, from 0 to 16 |
| `dark`, `light` | Colours for the dark and the light theme, written as `#rrggbb` |

| Colour | Where |
|---|---|
| `base` | The window behind everything |
| `glow1`, `glow2` | The two soft lights in the window, top left and bottom right |
| `panel` | The library, the page, the queue and the player bar |
| `raised` | Buttons, cards and fields |
| `text`, `muted` | Titles, and the quieter text below them |
| `accent` | The play button and everything that is switched on |
| `on_accent` | Text and icons on the accent colour |

Text always stays readable: Serenade makes a colour lighter or darker when its contrast is too low. The high contrast themes of Windows come before theme files.
