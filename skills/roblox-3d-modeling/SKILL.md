---
name: roblox-3d-modeling
description: Building 3D models in Roblox Studio from Parts with the ProNesiaCLI Build kit - faithful replicas of a reference image, part-by-part structure, precise 0.5-stud walls with exact door/window openings, and checking the result. Use whenever the user asks to build, make or model any object, prop, vehicle, building, furniture, plant or scene in Studio (buat model, bikin rumah, buat mobil, buat pohon), especially with an attached image.
---

# 3D modeling in Roblox Studio

Build what the user actually wants — the object in their picture or in their words — not a generic template. The numbers in the examples below are placeholders; every size comes from the object.

## Workflow

1. **Reference.**
   - With an image: analyse it before any code (see "Reading a reference image") and tell the user the short analysis.
   - Without an image: picture the real object and its parts.
2. **Task list.** Call `update_tasks` with one task per part group in build order (e.g. foundation, walls, roof, porch, doors & windows, details), then mark each task active/done as you go.
3. **Build part by part**, in stages for big builds: main structure first, then details on the same model (`local m = Build.get("Name")`).
4. **Check.** `return Build.finish(m)` and fix every Issue in the report.
5. **Compare.** Screenshot from the same angle as the reference, list the differences part by part, fix them. Repeat up to 3 rounds.
6. **Report** in 1-3 lines.

## Reading a reference image

- **What it is:** the object type, its style or period, and the camera angle of the photo.
- **Parts:** every visible part (base, body, roof, openings, trims, railings, posts, steps, decorations), and how they connect.
- **Proportions:** measure them from the picture as ratios.
  - Overall width : height : depth.
  - Each part relative to the whole (roof height vs wall height, overhang, post spacing).
  - Where each part sits.
- **Counts:** windows, panes, posts, steps, planks, rails, panels. Count them, don't guess.
- **Colours and materials:** colours as hex per part; materials (wood, plank, brick, plaster, metal, glass, thatch…).
- **Hidden sides:** infer them from symmetry and the style, and say so.
- **Scale:** pick one thing with a known real size (a door, a person, a step) and derive every other size from the measured ratios. 1 stud ≈ 28 cm; a player is about 5 studs tall.

The replica must keep the same silhouette, proportions, counts and colours. Do not simplify, swap in a "typical" design, or drop details that are visible.

## Basic rules

- **Walls are 0.5 studs thick.** Use `Build.walls` / `Build.wall`: doors and windows are cut as openings, and `Build.fillOpenings` fills them with doors and glass exactly the size of the hole.
- **Precise.** Parts meet exactly: no gaps, nothing floating, no two faces in the same plane (they flicker; offset details by a few hundredths of a stud).
- **Buildings in order:** foundation → walls → floors → roof → doors & windows → accessories.
- **Per part.** Every part goes in a named group by role (`group = "Roof"`), so the Explorer reads part by part.
- **Unions.** Static multi-part details can share a union key (`union = "RailingLeft"`) and become one union in `Build.finish`. Never union glass, lights, doors, wheels or moving parts.
- **Right shape for the job:** round things use `cylinder` / `ball`; slopes use `wedge` / `roof`; diagonal sticks use `beam`. Use symmetric halves with `Build.mirror`.
- **Plain Luau is fine** wherever it gives a more faithful shape (CFrame math, loops, CornerWedgePart, unions).

## Build kit API (preloaded when the code uses `Build.`)

```lua
local m = Build.model("Name", { replace = true })          -- in front of the camera on the terrain; at = Vector3 | "origin", yaw
-- Local coordinates: x left/right, y up from the ground (0), z front (-) / back (+).
Build.part(m, { name = "Seat", group = "Body", size = {w, h, d}, base = {x, y, z}, color = "wood", union = "Body" })
--   base = bottom centre (or pos = centre), rot = {x, y, z} degrees, material = "Wood", transparency
Build.box(m, { from = {x, y, z}, to = {x, y, z} })            -- span two corners
Build.beam(m, a, b, { thickness = t, round = true })          -- stick between two points
Build.cylinder(m, { radius = r, height = h, axis = "Y", base = {x, y, z} })
Build.ball(m, { radius = r, pos = {x, y, z} })
Build.wedge(m, { size = {w, h, d}, base = {x, y, z}, rot = {0, yaw, 0} })   -- slope faces -Z
Build.roof(m, { width = w, depth = d, height = h, base = {x, y, z}, overhang = o })   -- gable, ridge along X
Build.ring(m, { center = {x, y, z}, radius = r, count = n, size = {w, h, d} })
Build.mirror(parts, "X")                                       -- copies across x = 0 (Left <-> Right names)
Build.group(m, "Wheels")                                       -- same name returns the same group
Build.light(part, { range = r })

-- Buildings
local top = Build.foundation(m, { width = w, depth = d, height = h })
local g = Build.walls(m, { name = "Ground", width = w, depth = d, base = top, height = h,
  openings = { front = { { type = "door", at = offset, width = dw, height = dh } }, left = { { type = "window", at = offset, width = ww, height = wh, sill = s } } } })
--   at = offset from the wall middle (+x on front/back, +z on left/right); size them from the reference
local next = Build.floor(m, { width = w, depth = d, base = g.top })
Build.wall(m, { from = {x, z}, to = {x, z}, base = y, height = h, openings = { ... } })   -- one straight wall (any plan shape)
Build.fillOpenings(m, g, { door = "darkwood", frame = "white" })

return Build.finish(m)   -- groups loose parts, makes unions, pivots, selects, returns the quality report
```

Colours by name (each picks a matching material): wood, darkwood, lightwood, plank, bark, stone, darkstone, cobble, brick, concrete, marble, slate, roof, grass, leaf, dirt, sand, snow, water, glass, metal, steel, darkmetal, iron, gold, copper, rubber, fabric, white, black, gray, red, orange, yellow, green, blue, navy, purple, pink, brown, cream, neon, lamp. Or `"#rrggbb"` straight from the reference.

`references/scale.md` (typical real sizes) is only for requests with no picture and no size given. `references/recipes.md` shows API usage. Never copy its sizes or look.
