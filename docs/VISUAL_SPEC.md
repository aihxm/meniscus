# Visual specification

Version 2 keeps the measurements of the references and moves the material, type and motion closer to macOS.

Measured from the two reference clips (576 x 1024, 30 fps). Zoom level differs per shot, so
sizes were normalised against the menu-bar clock text and converted to logical pixels at 100 % scale.

## Reference 1: dark liquid glass (36 s)

| Time | Shot | What it fixes in the design |
|---|---|---|
| 0–3 s | Dock sweep | Magnification about 1.3x with a 2–3 icon falloff, label pill above the icon, bar grows with the icons |
| 4–7 s | Wide desktop | Wallpaper: nested round-cornered folds, black faces, 1 px bright lip, wide silver falloff behind the lip |
| 8–13 s | Window dragged under the dock | Glass is live: window content bends at the dock's lower edge and stays readable in the middle |
| 14–19 s | Control Centre | No outer container. Separate glass tiles, light refracts at each rim |
| 20–25 s | Device panel | Thick graphite glass, device art, three charge rings, pill button, panel shrinks when the button goes away |
| 26–32 s | Spotlight | Alt+Space, pill that grows into a list, filter chips, inline "Open" hint, selected row as a lighter slab |

Sampled colours: void `#000000`, fold face `#0f0f11`, silver at the lip `#676871`, mid falloff `#3c3c42`,
far falloff `#121214`, dock over black `#131313`, tile over black `#212121`, device panel `#46464a`,
launcher `#1a1c20`, selected row `#3b3b3b`, accent `#0078fc`, ring green `#30d158`.

## Reference 2: blue / teal liquid glass (35 s)

| Time | Shot | What it fixes in the design |
|---|---|---|
| 0–4 s | Dock sweep | Nearly clear dock over a busy wallpaper, dark indicators, light icon plates |
| 4–8 s | Spotlight, light | Milky white frosted glass, dark text, strong blur |
| 9–14 s | Settings | Sidebar 1/3, content 2/3, live light/dark switch, live dock size |
| 14–18 s | Menu bar, Control Centre | Menus as teal-tinted glass, tiles pick up the wallpaper colour |
| 18–25 s | Device panel | Same layout as reference 1, with the light streaks visible through the glass |

Sampled colours: pale lobe `#cfe9f3`, lobe body `#74bcd9`, teal shade `#207692`, deep teal `#0a5268`,
cavity `#00111a`, light glass over teal `#b2d0de`, dark settings content `#272727`, sidebar `#18262c`.

## Shared design system

| Token | Value |
|---|---|
| Grid | 4 px. Panel padding 16, tile gap 14 |
| Dock | Icon 52, pitch 64, bar height 76, radius 24, 8 px above the screen edge |
| Menu bar | Height 30, text 13 semibold |
| Control Centre | Width 300. Circle 64, pill 143 x 64, media tile 143 x 142, slider tile 300 x 64 |
| Control Centre pages | One slab, 300 wide. Head 56 with the way back on the left and the switch on the right, rows 46, one button at the foot |
| Application grid | Seven columns, icon 44, row 92, inside the launcher |
| Window groups | Cards 236 x 190, desktops as pills 130 x 30, workspaces 180 x 74 |
| Launcher | Width 640, input row 58, result row 52, radius 28 |
| Device panel | 280 wide, radius 26 |
| Corners | Superellipse, never a plain circular arc, except capsules |
| Type | San Francisco if installed, else Inter, else Segoe UI Variable |
| Type scale | 8.5 and 10.5 fine print, 11.5 caption, 12 label, 13 body and names, 15 headline, 19 title, 21 search field, 34 and 38 large figures. Nothing in between |
| Line height | 1.31 times the size up to 15, 1.2 times from 19 on, rounded to whole pixels |
| Figures | Equal width wherever a number changes in place |
| Weights | 400 text, 600 names and headings, 300 large numerals. 700 only for the name of the program in front, today's date and the name Meniscus |
| Tracking | Follows the size the way San Francisco does: tighter when large, open when small |
| Alignment | Text is centred on the height of its capitals, so it sits level with the icon beside it |
| Icons | Segoe Fluent Icons for system glyphs, real application icons everywhere else. The thin frame Windows draws around icons that are too small is removed |
| System bar | Capsule 600 x 40, opens to 852 x 436 |
| Notification Centre | 340 wide. Small widget 164 x 164, wide widget 340 x 124 |

### Materials

| Level | Material | Used by | Character |
|---|---|---|---|
| Primary | Dock | dock | Polished slab, nearly clear. Content behind stays recognisable and bends hard at the rim |
| Primary | Panel | system bar, launcher, settings, window groups, device panel | Thick and deep, quiet enough to read on |
| Secondary | Thin | notifications, menus, widgets, labels | Light and delicate |
| Secondary | Bar | menu bar | Clear until a window sits behind it |
| Interactive | Tile | Control Centre tiles and circles | A small lens with a strong rim |
| Interactive | Lens | buttons, knobs, thumbs | Rests on other glass. Rises under the pointer, sinks when pressed |
| Interactive | Lit | switched on | Bright and solid |
| Liquid | Liquid | music, weather, clock header, device card | Two colours that run into each other along slow waves. Moves when the pointer stirs it and comes to rest by itself |

What makes it glass rather than grey acrylic: the background is bent, not only blurred; every side of the rim takes the
colour of what lies next to it; light comes from the top left and returns weaker on the opposite side; bright things behind
it bloom inside. On black, where there is nothing to bend, the lamp keeps a minimum strength, so the shape stays visible.

Text has to reach a contrast of 4.5 on every material over black and over white wallpaper. A test checks that. Covers and
weather colours are darkened or lightened until their text is readable.

### Motion

| Spring | Used for | Overshoot | There after | Stops after |
|---|---|---|---|---|
| Quick | hover, press | none | 175 ms | 271 ms |
| Smooth | colours, fades | none | 300 ms | 429 ms |
| Snap | switches, selections, things moved by hand | 0.3 % | 221 ms | 408 ms |
| Open | surfaces that appear | 1.3 % | 387 ms | 554 ms |
| Morph | system bar opening into its panel | 0.6 % | 304 ms | 596 ms |
| Close | surfaces that leave | none | 237 ms | 350 ms |
| Magnify | dock under the pointer | 0.1 % | 175 ms | 267 ms |

A test keeps overshoot below 2 % and every movement below 0.45 s. "Stops" is when the last frame is drawn.

Critically damped or slightly under-damped springs, never fixed-length easing, so an interrupted
animation keeps its velocity. Panels open by condensing: opacity, 0.94 to 1 scale and the refraction
strength rise together. Closing is faster than opening. Reduced motion keeps only opacity.

### Originality

The wallpapers are procedural and original. They follow the structure of the references (nested lit
folds; a fan of glossy lobes) without tracing either image. Name, mark and layout code are original too.
