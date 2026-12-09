# Akapela design system: Neon Night

The visual language of the app. Tokens live in `app/assets/css/main.css`; this file says what they are for. Read it before touching UI. The layout and navigation are not part of the design system: changing them is a separate decision.

## 1. Atmosphere

The karaoke bar at midnight. Purple-black rooms, the logo's lime as a neon tube, and violet as its partner. The interface stays dark and quiet so the cover art and the singing carry the colour, and the neon is kept for what matters: the primary action, the thing that is moving, and the line being sung.

- **Neon is functional, never decorative.** Lime marks the primary action and active state. The violet → lime gradient marks progress and the current Lyrics line. A glow means "press this".
- **On the Sing page**, the cover art and the neon current line are the only colour. Everything else recedes.
- **The logo never changes.** `public/logo.svg` is a lime square (`#87EA5C`) with a forest-green glyph (`#083400`). Those two colours are the brand: lime as the fill, forest as the ink on it.

## 2. Colour

Dark is the base theme; Light overrides it (`[data-theme]` or the system preference, via `useTheme`).

| Token | Dark | Light | Use |
|---|---|---|---|
| `ground` | `#0E0A16` | `#F8F6FC` | Page background |
| `surface` | `#171121` | `#F1EDF8` | Panels, the PlayerBar |
| `surface-mid` | `#1C1528` | `#E9E3F3` | Inputs, secondary buttons |
| `card` / `card-alt` | `#211932` / `#261D39` | `#E3DCEF` / `#DBD2EA` | Raised items, hover |
| `border` / `border-light` | `#342847` / `#5D4D78` | `#DDD5EA` / `#AB9FC2` | Hairlines, outlined controls |
| `text` | `#F6F2FF` | `#170F26` | Body text |
| `text-muted` / `text-soft` | `#A99CC0` / `#CDC4DE` | `#655A7C` / `#3D3352` | Secondary text |
| `accent` | `#87EA5C` | `#87EA5C` | **Fills only**: primary buttons, toggles that are on, badges |
| `accent-ink` | `#083400` | `#083400` | Text and icons on `accent` |
| `accent-text` | `#9CF074` | `#2F6B12` | The accent as text or a thin icon on a ground |
| `violet` | `#C46BFF` | `#7A2FD6` | The lime's partner; the start of the neon gradient |
| `negative` / `warning` / `announcement` | `#FF6B85` / `#FFB84D` / `#8FB3FF` | `#C8193D` / `#8A5A00` / `#3A4FD6` | Status |

Rules:

- Never put `text-accent` on a ground. Lime on `#F8F6FC` fails contrast, so text and thin icons use `text-accent-text`. The exception is an icon over cover art, which stays `text-accent`.
- `bg-accent` always carries `text-accent-ink`, in both themes.

## 3. Type

**Figtree**, self-hosted under `app/assets/fonts`, with the CJK fallback stack in `--font-sans`. It is the closest open match to Spotify's Circular: rounded, friendly and bold.

- Page titles: `text-3xl font-extrabold tracking-tight`. Panel headings (Stems, Takes, Settings sections): `text-lg font-extrabold tracking-tight`.
- Buttons, chips and labels are sentence case, bold. **No all-caps**, with one exception: the small violet eyebrow above a title (`text-xs font-bold uppercase tracking-[1.4px] text-violet`), as on the Track page.
- The current Lyrics line is the largest type in the app, and the only gradient text.

## 4. Components

- **Primary button**: `rounded-pill bg-accent shadow-glow text-accent-ink`, bold. One per view where possible: the glow loses meaning when everything has it.
- **Round transport button** (play, record): `rounded-full bg-accent shadow-glow`.
- **Secondary button**: `bg-surface-mid` or outlined with `border-light`, `text-text`.
- **Toggles that are on**: `bg-accent text-accent-ink`, no glow.
- **Progress** (imports, separation, renders, updates, mic level): a pill track with a `bg-neon` fill.
- **Sliders**: every range input carries `v-range-fill` and `range-neon`: a thin track filled with the gradient up to a white, lime-ringed thumb. The directive (`app/plugins/range-fill.ts`) keeps `--range-fill` in step with the value, because WebKit has no progress pseudo-element.
- **Current Lyrics line**: `text-neon`. Other lines are `text-text/30`. Hovering a line must not paint over the current line's gradient.
- **Cards**: `bg-surface`, hover to `bg-surface-mid`, 8px radius, no border.

## 5. Shape

Pills for buttons, inputs and chips; circles for transport controls; 6–8px radius for cards and covers. There are no sharp corners and no chamfers.

## 6. Depth

- `shadow-glow`: the neon glow on primary actions. `0 0 22px` lime at 45% in Dark; softer and greener in Light.
- `shadow-heavy`: dialogs, menus. `shadow-medium`: covers and floating cards.
- Surfaces step up in lightness (`ground` → `surface` → `surface-mid` → `card`) rather than using borders.

## 7. Do and don't

Do:
- Let cover art be the loudest thing on a page.
- Use the gradient only on things that move or are happening now.
- Check every new colour in both themes.

Don't:
- Recolour or restyle the logo.
- Use Spotify's green (`#1ED760`). Akapela's green is the logo's lime.
- Add glow or gradient to static decoration, borders or headings.

## 8. Implementation notes

- **Fonts**: Figtree is self-hosted; nothing is loaded from a third-party CDN, since the app is self-hosted.
- **Cover art**: the YouTube thumbnail at import, replaced by album art from Genius once the Song is confirmed. Tracks with no artwork get a generated placeholder (`server/lib/cover.ts`): a purple-black tile in the app's ground shades with the title's initial in muted lavender. It is nearly colourless on purpose, so it never competes with real artwork.
- **Theme colour**: the `theme-color` meta and the PWA manifest use the ground (`#0E0A16` Dark, `#F8F6FC` Light), set in `nuxt.config.ts`, `app.vue` and `error.vue`.
- **Website**: `site/src/styles/tokens.css` copies the app's tokens by hand under the same names. It carries a violet and a lime bloom behind the page, a glowing primary installer button, and one gradient word in the headline.
- **Desktop shell**: the window background in `desktop/src/main.ts` and the splash screen in `desktop/src/splash.ts` repeat the Dark tokens by hand, since they render before the app loads.
