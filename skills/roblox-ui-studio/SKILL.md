---
name: roblox-ui-studio
description: Design high-quality Roblox game UI (shops, inventories, HUDs, settings, loading screens, reward popups, codes, summon banners, crafting) and build it in Studio as real Instances through the rbxui pipeline (ui_check, ui_install, ui_pull, ui_examples). Use for ANY GUI work - ScreenGui, menu, button style, HUD, "simulator / cartoony / stud style" UI, UDim2, AnchorPoint, UIListLayout, UIGradient, 9-slice, a UI from a reference image, or UI "like" a hit game (Grow a Garden, Pet Simulator 99, Adopt Me, Blox Fruits, Steal a Brainrot, RIVALS, DOORS, Brookhaven, Dress to Impress, Anime Vanguards, Fisch, 99 Nights, BedWars, Blade Ball, MM2).
---

# Roblox UI — the RbxUI pipeline

Based on [RbxUI Studio](https://github.com/MarkRuiz00/RbxUiStudio) (MIT; see LICENSE-rbxui-studio.txt). Engine facts were checked against create.roblox.com/docs; anything not confirmed there is marked **⚠️ unverified** in the references.

You design a screen as an **rbxui document**: a JSON tree of real Roblox Instances. You check it, install it in StarterGui, look at it in the viewport and fix it.

## Golden rules

1. **Scale for layout, Offset for detail.** Containers and screen placement use `Scale`; borders, padding and icon gaps use `Offset`. → references/ui-udim2.md
2. **AnchorPoint is 0, 0.5 or 1**, matching where the element is pinned (right edge → `AnchorPoint.X = 1`). → references/ui-anchorpoint.md
3. **Lock shapes with `UIAspectRatioConstraint`** so buttons and cards don't stretch. → references/ui-aspect-ratio.md
4. **Let layouts place children** (`UIListLayout`, `UIGridLayout`, `UIPadding`); never hand-place 20 slots. → references/ui-layouts.md
5. **Respect the safe area and top bar**: nothing important in the top 58 px or the mobile thumb corners. → references/ui-safe-area.md
6. **Text stays readable**: `TextScaled` + `UITextSizeConstraint`, never below 9 px on a phone. → references/ui-text.md
7. **One style per game**: one palette, one corner radius, one stroke width, one font family. → references/style-guide.md
8. **Textures are reused, colour is separate**: one white/grayscale texture tinted with `ImageColor3` / `UIGradient`. → references/ui-images.md
9. **Follow genre conventions**: players already know where top games put money, menus, close and the hotbar. → references/game-conventions.md
10. **Look before you ship**: install, screenshot, compare, run references/checklist.md.

## Workflow

1. **Understand the screen**: who uses it, on what device (phone first), and the one main action.
2. **Pick a style** (references/style-simulator.md, style-cartoony.md, style-stud.md, style-minimal.md).
   - Read how the hit game of that genre lays it out (references/game-*.md).
   - Asked for "like <game>"? Copy the **pattern**, never the art.
   - With a reference image, match its layout, proportions, colours and components instead.
3. **Start from a template when one fits.** `ui_examples` lists 15 tested UIs; `ui_examples {id}` returns one. Its design notes are in references/example-<id>.md.
4. **Write the whole screen** as one rbxui document (references/rbxui-format.md; behaviour in rbxui-interactions.md; patterns in rbxui-recipes.md).
5. **`ui_check`**, then fix the errors and the warnings that matter (references/rbxui-mistakes.md).
6. **`ui_install`.** It builds the screen in StarterGui and installs the RbxUINative LocalScript; one Ctrl+Z undoes it.
7. **Look.** Screenshot the viewport (StarterGui shows in edit mode), compare with the intent / reference and references/checklist.md, fix, and install again. 2-4 rounds is normal.
8. **Existing GUI?** `ui_pull {names}` (or with it selected) gives its rbxui. Edit that JSON and `ui_install` it again. `ui_list` shows what is in StarterGui.

## Document shape (short — full spec in references/rbxui-format.md)

```json
{ "format": "rbxui", "version": 1, "name": "MyGameUI",
  "screens": [ { "ClassName": "ScreenGui", "Name": "ShopScreen",
    "design": { "width": 1280, "height": 720, "autoScale": true },
    "props": { "ResetOnSpawn": false },
    "children": [
      { "ClassName": "ImageButton", "Name": "ShopButton",
        "props": { "AnchorPoint": [0, 0.5], "Position": [0, 16, 0.5, 0], "Size": [0, 96, 0, 96], "BackgroundColor3": "#FFC21E", "Image": "" },
        "interactions": [ { "trigger": "click", "action": "toggle", "target": "ShopWindow", "animation": "pop" } ],
        "buttonFx": { "hover": 1.06, "press": 0.9 },
        "children": [ { "ClassName": "UICorner", "Name": "Corner", "props": { "CornerRadius": [0, 16] } } ] },
      { "ClassName": "Frame", "Name": "ShopWindow", "props": { "Visible": false, "AnchorPoint": [0.5, 0.5], "Position": [0.5, 0, 0.5, 0], "Size": [0, 760, 0, 480] } }
    ] } ] }
```

Value types:

| Type | Written as |
|---|---|
| Color3 | `"#RRGGBB"` |
| UDim2 | `[xScale, xOffset, yScale, yOffset]` |
| UDim | `[scale, offset]` |
| Vector2 | `[x, y]` |
| Enums | the item name as a string |
| FontFace | `{ "family": "FredokaOne", "weight": "Bold", "style": "Normal" }` |
| ColorSequence | `[[0, "#hex"], [1, "#hex"]]` |

Auto-scale works from the 1280×720 design canvas, so sizes may be Offset pixels. Top-level positions use **Scale + AnchorPoint**.

## Images

`Image` / `HoverImage` / `PressedImage` accept:
- `rbxassetid://…`: already on Roblox.
- `attachment:<id>`: an image the user attached in the AI tab. `ui_install` uploads it to Roblox (as the signed-in Studio user) and remembers the asset id.
- `""`: no image.

Keep images at 1024 px or less, use white/grayscale art tinted by colour, and never bake text into images.

## Beyond open/close

Purchases, data, cooldowns and live numbers go in LocalScripts/Scripts that **reference** the installed UI by name, e.g. `PlayerGui:WaitForChild("ShopScreen").ShopWindow`. Don't rebuild the UI with `Instance.new`.

## Reference map

- `ui-*.md`: engine fundamentals. UDim2, AnchorPoint, aspect ratio, layouts, modifiers, 9-slice, images, safe area, ZIndex, text, responsive, animation.
- `style-*.md`: style families (simulator, cartoony, stud, minimal) and texture resources.
- `game-*.md`: teardowns of 20 hit games, plus `game-conventions.md` for the 16 shared conventions.
- `example-*.md`: design notes of the 15 templates (`ui_examples`).
- `rbxui-*.md`: format, interactions, recipes, common mistakes.
- `checklist.md`: the final check.
