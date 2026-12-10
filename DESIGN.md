# Akapela design system: Neon Night

The visual language of the app. Tokens live in `app/assets/css/main.css`; this file says what they are for. Read it before touching UI. Section 5 describes the layout, called Stage.

## 1. Atmosphere

The karaoke bar at midnight. Purple-black rooms, the logo's lime as a neon tube, and violet as its partner. The interface stays dark and quiet so the cover art and the singing carry the colour, and the neon is kept for what matters: the primary action, the thing that is moving, and the line being sung.

- **Neon is functional, never decorative.** Lime marks the primary action and active state. The violet → lime gradient marks progress. A glow means "press this".
- **On the Sing page**, the cover art is the only colour. The current Lyrics line is plain white at full brightness, and everything else recedes.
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
| `rec` | `#FF2B5E` | `#E0124A` | The record button only |
| `negative` / `warning` / `announcement` | `#FF6B85` / `#FFB84D` / `#8FB3FF` | `#C8193D` / `#8A5A00` / `#3A4FD6` | Status |

Rules:

- Never put `text-accent` on a ground. Lime on `#F8F6FC` fails contrast, so text and thin icons use `text-accent-text`. The exception is an icon over cover art, which stays `text-accent`.
- `bg-accent` always carries `text-accent-ink`, in both themes.

## 3. Type

**Figtree**, self-hosted under `app/assets/fonts`, with the CJK fallback stack in `--font-sans`. It is the closest open match to Spotify's Circular: rounded, friendly and bold.

- Page titles: `text-4xl font-black sm:text-5xl`. The singer's name on Tonight is the largest word in the app outside the Sing page (`text-6xl sm:text-8xl font-black`). Panel headings (Stems, Takes, Settings sections): `text-lg font-extrabold tracking-tight`.
- Buttons, chips and labels are sentence case, bold. **No all-caps**, with one exception: the small violet eyebrow above a title (`text-xs font-bold uppercase tracking-[1.4px] text-violet`), as on the Track page.
- The current Lyrics line is the largest type in the app. It is plain `text-text`, never a gradient, so it stays easy to read mid-song.

## 4. Components

- **Primary button**: `rounded-pill bg-accent shadow-glow text-accent-ink`, bold. One per view where possible: the glow loses meaning when everything has it.
- **Round transport button** (play, record): `rounded-full bg-accent shadow-glow`.
- **Secondary button**: `bg-surface-mid` or outlined with `border-light`, `text-text`.
- **Toggles that are on**: `bg-accent text-accent-ink`, no glow.
- **Progress** (imports, separation, renders, updates, mic level): a pill track with a `bg-neon` fill.
- **Sliders**: every range input carries `v-range-fill` and `range-neon`: a thin track filled with the gradient up to a white, lime-ringed thumb. The directive (`app/plugins/range-fill.ts`) keeps `--range-fill` in step with the value, because WebKit has no progress pseudo-element.
- **Current Lyrics line**: `text-text`. Other lines are `text-text/30`, brightening to `text-text/60` on hover.
- **Panels**: `rounded-[20px] bg-surface p-5`, no border. Dialogs use the same radius.
- **Posters** (`TrackCard`): full-bleed cover, the title and artist on a dark gradient at the bottom, edit and delete on hover, and a round lime add-to-queue button always visible.
- **Faders** (`range-fader`): vertical sliders for the Stem Levels, Reverb and Low-pass on the Mixing desk.
- **Record button**: a big `bg-rec` circle. While recording, the mic level runs around it as a conic ring.

## 5. Layout: Stage

The app is laid out like a stage. What is happening now is the biggest thing on the screen, and everything else waits underneath.

- **Navigation**: one top bar with the Tonight, Library and Jobs tabs as a pill, the search-or-paste box, Import and Settings (`AppNav`). It sits inside the title bar on the desktop and PWA (`TitleBar`), and is the page header in a browser (`AppHeader`). On a phone the tabs move to a bottom bar (`MobileTabs`). Tab badges are circles.
- **Search or paste**: one box. Typing searches the Library (`/library?q=`); pasting a link and pressing Enter imports it.
- **Tonight** (`/`, home): a stage card with who is up now in huge type over their song's blurred cover, Start singing and Skip, and Next up beside it. Below it, a shelf of posters to pick from. Before the first import, the stage is the first-run card instead.
- **Library** (`/library`): sort, grid or list view, filter chips with counts, and posters.
- **Track**: a sticky poster on the left; the Mixing desk (pitch and tempo readouts, faders), then the Lyrics, Song, Takes and Stems panels on the right.
- **Sing**: immersive, with no navigation or mini player. A slim header names who is singing and who is next, the Lyrics are centred, and the record button sits at the bottom between the transport controls.
- **Mini player**: a floating pill, shown only while a Track is loaded.

## 6. Shape

Pills for buttons, inputs and chips; circles for transport controls and avatars; 20px for panels and dialogs; 16px for posters; 24px for the stage card. There are no sharp corners and no chamfers.

## 7. Depth

- `shadow-glow`: the neon glow on primary actions. `0 0 22px` lime at 45% in Dark; softer and greener in Light.
- `shadow-heavy`: dialogs, menus. `shadow-medium`: covers and floating cards.
- Surfaces step up in lightness (`ground` → `surface` → `surface-mid` → `card`) rather than using borders.

## 8. Do and don't

Do:
- Let cover art be the loudest thing on a page.
- Use the gradient only on things that move or are happening now.
- Check every new colour in both themes.

Don't:
- Recolour or restyle the logo.
- Use Spotify's green (`#1ED760`). Akapela's green is the logo's lime.
- Add glow or gradient to static decoration, borders or headings.

## 9. Implementation notes

- **Fonts**: Figtree is self-hosted; nothing is loaded from a third-party CDN, since the app is self-hosted.
- **Cover art**: the YouTube thumbnail at import, replaced by album art from Genius once the Song is confirmed. Tracks with no artwork get a generated placeholder (`server/lib/cover.ts`): a purple-black tile in the app's ground shades with the title's initial in muted lavender. It is nearly colourless on purpose, so it never competes with real artwork.
- **Theme colour**: the `theme-color` meta and the PWA manifest use the ground (`#0E0A16` Dark, `#F8F6FC` Light), set in `nuxt.config.ts`, `app.vue` and `error.vue`.
- **Website**: `site/src/styles/tokens.css` copies the app's tokens by hand under the same names. It follows the Stage layout: a centred hero with decorative Lyrics lines drifting above the headline, one gradient word in the headline, installers as a row of pills with the visitor's own platform lit, the demo framed as the stage, and the features as poster cards.
- **Desktop shell**: the window background in `desktop/src/main.ts` and the splash screen in `desktop/src/splash.ts` repeat the Dark tokens by hand, since they render before the app loads.
