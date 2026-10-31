# Examples

Complete UIs in rbxui format. Every file passes `ui_check` (official Roblox API check + import + render in RbxUI Studio).
Get one with `ui_examples` (id = file name, e.g. `shop`). Their textures (`assets/ui-resources/…`) come from ui-resources.com and are not bundled: `ui_install` leaves them empty, so swap in your own `rbxassetid://…` or an attached image (`attachment:<id>`), or drop those layers.

| Example | Style | Shows | Render |
|---|---|---|---|
| [Simulator HUD](example-simulator-hud.md) | simulator | currency pills, 2×2 side menu with badge, boost button with sunburst, XP bar |  |
| [Shop](example-shop.md) | simulator | window + header + tabs, scrolling grid of product cards, Robux prices, open/close interactions |  |
| [Inventory](example-inventory.md) | stud | square/black-stroke look, search TextBox, rarity-colored slots, details panel |  |
| [Settings](example-settings.md) | minimal | toggles, slider, segmented control, rows with dividers |  |
| [Loading screen](example-loading-screen.md) | minimal | full-screen overlay, gradient title, progress bar, `IgnoreGuiInset` |  |
| [Daily reward](example-daily-reward.md) | cartoony | 7-day grid, claimed/today/locked states, ribbon title |  |
| [Rebirth popup](example-rebirth-popup.md) | simulator | confirmation popup, before → after stats, flex buttons |  |
| [Codes](example-codes.md) | simulator | TextBox input, redeem button, status message |  |
| [Stud shop + HUD](example-stud-shop-hud.md) | stud (3D blocks) | 3D stud blocks (face + lip + outer stroke), 3D text, teleport buttons, hero offer + dev products — from a Figma tutorial |  |

### Inspired by hit games

Built from the patterns in [../juegos/](game-conventions.md) — original art, same ideas.

| Example | Patterns from | Shows | Render |
|---|---|---|---|
| [Garden restock shop](example-garden-shop.md) | Grow a Garden | teleport tabs, restock timer, stock rows, rarity blocks, expandable buy row (coins · Robux · gift) |  |
| [Pet inventory](example-pet-inventory.md) | Pet Simulator 99 | white window, breaking title icon, category rail, tile-less grid, box-less HUD, menu with badges |  |
| [Arena HUD](example-arena-hud.md) | RIVALS, Blade Ball | score + timer, killfeed, tasks, tilted menu, BLOCK/ABILITY with key badges, HP and ammo |  |
| [Summon banner](example-summon-banner.md) | Anime Vanguards | banner list, slanted header, featured units, summon x1/x10, pity bars, boost offers |  |
| [Crafting bench](example-crafting-bench.md) | 99 Nights in the Forest | tiered sections, locked/unknown tiles, costs in red, details pane, CRAFT |  |
| [Collection index](example-collection-index.md) | Fisch / Fish It! | progress, location filter, `??` missing entries, rarity card with odds, mutations |  |

**Icons:** the emoji glyphs (🛒 🐾 🪙…) are placeholders so the examples work without third-party art. Replace them with
`ImageLabel`s of your own icon set (editor → Iconos → Online, or the packs in [../estilos/resources.md](style-resources.md)).
Roblox renders emoji with its own font, so they look different in-game.
