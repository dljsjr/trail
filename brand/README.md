# Trail visual identity

Trail's look borrows from vintage national park trail markers: a pine-green shield, a mountain ridgeline, and a commit graph. In the graph, the parchment line is the code's history, and the orange branch is the task history that leaves it and runs alongside without merging back, as Trail's data sits in its own Git ref. The result should feel rugged, approachable, and utilitarian, like a dependable command-line tool.

## Logo

![Trail logo](https://git.dougstephen.dev/api/git/trail/trail/content/brand/trail-logo-light.svg?rev=HEAD#gh-light-mode-only)
![Trail logo](https://git.dougstephen.dev/api/git/trail/trail/content/brand/trail-logo-dark.svg?rev=HEAD#gh-dark-mode-only)

| Asset | Use |
| --- | --- |
| `trail-logo-light.svg` | Full lockup on light backgrounds |
| `trail-logo-dark.svg` | Full lockup on dark backgrounds |
| `trail-icon.svg` | The shield alone, square with even padding, for avatars and compact places |
| `trail-icon-512.png`, `trail-icon-1024.png` | The shield as transparent PNGs, for places that don't take SVG |

All SVGs are transparent, with outlined lettering, so they need no fonts or raster images.

## Palette

| Token | Hex | Role |
| --- | --- | --- |
| Pine | `#23483C` | Primary brand color, shield, light-mode wordmark |
| Parchment | `#EDE3C9` | Badge details and dark-mode wordmark |
| Trail Blaze | `#D97940` | Task-history branch and accents |
| Canvas | `#F5EFDF` | Optional light background |

Trail Blaze is an accent, not a body-text color.

## Typography

The wordmark is bold uppercase sans-serif (DejaVu Sans Bold), and technical labels are monospace (DejaVu Sans Mono). Use the outlined logo rather than retyping it. Surrounding documentation can use native system fonts and the renderer's monospace.

## Usage

Keep the aspect ratio, colors, and internal geometry, and leave room around the mark. Use the shield alone when the full lockup would make the tagline too small to read. Avoid gradients, shadows, stretched lettering, and busy backgrounds.

The root README shows the logo with a `<picture>` element, which picks the dark lockup when the reader's system prefers a dark theme:

```html
<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://git.dougstephen.dev/api/git/trail/trail/content/brand/trail-logo-dark.svg?rev=HEAD">
    <source media="(prefers-color-scheme: light)" srcset="https://git.dougstephen.dev/api/git/trail/trail/content/brand/trail-logo-light.svg?rev=HEAD">
    <img alt="Trail — Git-native task tracking" src="https://git.dougstephen.dev/api/git/trail/trail/content/brand/trail-logo-light.svg?rev=HEAD" width="480">
  </picture>
</p>
```

The URLs are absolute because the forge does not resolve relative image paths. The forge's renderer also drops `<picture>`, `<source>`, and `width`, so it shows the light lockup from the `<img>` at the SVG's own size, 480 by 218.
