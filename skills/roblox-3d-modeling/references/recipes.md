# Build kit usage examples

These show how the API fits together (building order, mirror, groups, unions). They are **not designs to copy**: take every size, count, colour and style from the user's reference image or request instead.

## House (2 storeys) — the building order

Foundation → walls with openings → floor/ceiling → roof → doors & windows → accessories.
Walls are always 0.5 thick and built by `Build.walls`; doors/windows by `Build.fillOpenings` so they match the holes exactly.

```lua
local m = Build.model("House", { replace = true })
local W, D = 24, 18
-- 1. Foundation
local y = Build.foundation(m, { width = W, depth = D, height = 1 })
-- 2. Ground-floor walls: openings are cut precisely ("at" = offset from the wall middle)
local ground = Build.walls(m, { name = "Ground", width = W, depth = D, base = y, height = 11, openings = {
	front = { { type = "door", at = 0 }, { type = "window", at = -7 }, { type = "window", at = 7 } },
	back = { { type = "window", at = -5, width = 3 }, { type = "window", at = 5, width = 3 } },
	left = { { type = "window", at = 0, width = 5 } },
	right = { { type = "door", at = 3, width = 3.5 } },
} })
-- 3. Floor of the next storey, then its walls, then the ceiling
local y2 = Build.floor(m, { name = "UpperFloor", width = W, depth = D, base = ground.top })
local upper = Build.walls(m, { name = "Upper", width = W, depth = D, base = y2, height = 10, openings = {
	front = { { type = "window", at = -6 }, { type = "window", at = 6 } },
	back = { { type = "window", at = 0, width = 6, height = 3, sill = 4 } },
} })
local y3 = Build.floor(m, { name = "Ceiling", width = W, depth = D, base = upper.top })
-- 4. Roof
Build.roof(m, { name = "Roof", width = W, depth = D, height = 7, base = {0, y3, 0}, overhang = 1, color = "roof" })
-- 5. Doors and windows (exactly the size of their openings, frames on both faces)
Build.fillOpenings(m, ground, { door = "darkwood", frame = "white" })
Build.fillOpenings(m, upper, { frame = "white" })
-- 6. Accessories
Build.box(m, { name = "Step", from = {-3, 0, -D / 2 - 2}, to = {3, y, -D / 2 - 0.5}, color = "stone" })
Build.box(m, { name = "Chimney", from = {6, y3 - 1, 3}, to = {8, y3 + 9, 5}, color = "brick" })
local lamp = Build.box(m, { name = "PorchLamp", from = {2.6, 9.6, -D / 2 - 0.4}, to = {3.2, 10.4, -D / 2}, color = "lamp" })
Build.light(lamp, { range = 14 })
return Build.finish(m)
```

Single straight wall (garden wall, shop front): `Build.wall(m, { name = "ShopFront", from = {-10, -5}, to = {10, -5}, base = 1, height = 12, openings = {...} })`, then `Build.fillOpenings(m, wallRecord)`.

## Tree (broadleaf)

```lua
local m = Build.model("OakTree", { replace = true })
Build.cylinder(m, { name = "Trunk", radius = 1.1, height = 13, base = {0, 0, 0}, color = "bark" })
for i, r in ipairs({ {2.2, 0.8}, {-2, -1}, {0.6, 2.2} }) do                  -- roots
	Build.beam(m, {0, 1.2, 0}, {r[1], 0, r[2]}, { name = "Root" .. i, thickness = 0.7, round = true, color = "bark" })
end
Build.beam(m, {0, 8, 0}, {4, 12, 1}, { name = "BranchA", thickness = 0.7, round = true, color = "bark" })
Build.beam(m, {0, 9, 0}, {-3.5, 13, -1.5}, { name = "BranchB", thickness = 0.6, round = true, color = "bark" })
Build.ball(m, { name = "Canopy", radius = 6, pos = {0, 15, 0}, color = "leaf" })
Build.ball(m, { name = "CanopyA", radius = 4, pos = {4, 13, 1}, color = "darkleaf" })
Build.ball(m, { name = "CanopyB", radius = 4, pos = {-3.5, 14, -1.5}, color = "leaf" })
Build.ball(m, { name = "CanopyTop", radius = 3.5, pos = {0.5, 19.5, 0.5}, color = "darkleaf" })
return Build.finish(m)
```

## Pine tree (stacked pyramids)

```lua
local m = Build.model("PineTree", { replace = true })
Build.cylinder(m, { name = "Trunk", radius = 0.8, height = 6, base = {0, 0, 0}, color = "bark" })
local tiers = { {w = 10, h = 6, y = 4}, {w = 8, h = 5.5, y = 8}, {w = 6, h = 5, y = 11.5}, {w = 3.5, h = 4, y = 14.5} }
for t, tier in ipairs(tiers) do
	Build.ring(m, { radius = tier.w / 4, count = 4 }, function(i, angle, point)
		return Build.wedge(m, { name = "Tier" .. t .. "Side" .. i, size = {tier.w, tier.h, tier.w / 2},
			base = {point.X, tier.y, point.Z}, rot = {0, angle + 180, 0}, color = if t % 2 == 0 then "darkleaf" else "leaf" })
	end)
end
return Build.finish(m)
```

## Chair

```lua
local m = Build.model("Chair", { replace = true })
local legs = { Build.box(m, { name = "LegFrontLeft", from = {-1, 0, -1}, to = {-0.7, 2, -0.7}, color = "darkwood" }) }
table.insert(legs, Build.box(m, { name = "LegBackLeft", from = {-1, 0, 0.7}, to = {-0.7, 4.6, 1}, color = "darkwood" }))
Build.mirror(legs, "X")
Build.box(m, { name = "Seat", from = {-1.1, 2, -1.1}, to = {1.1, 2.3, 1.1}, color = "wood" })
Build.box(m, { name = "RailFront", from = {-0.7, 0.8, -0.95}, to = {0.7, 1, -0.75}, color = "darkwood" })
Build.box(m, { name = "RailSideLeft", from = {-0.95, 0.8, -0.7}, to = {-0.75, 1, 0.7}, color = "darkwood" })
Build.mirror({ m.RailSideLeft }, "X")
for i = 0, 2 do                                                                   -- backrest slats
	Build.box(m, { name = "BackSlat" .. i, from = {-0.7, 2.9 + i * 0.55, 0.75}, to = {0.7, 3.2 + i * 0.55, 0.95}, color = "wood" })
end
Build.box(m, { name = "BackTop", from = {-1, 4.4, 0.7}, to = {1, 4.7, 1}, color = "darkwood" })
return Build.finish(m)
```

## Table

```lua
local m = Build.model("DiningTable", { replace = true })
Build.box(m, { name = "Top", from = {-3.2, 2.7, -1.8}, to = {3.2, 3, 1.8}, color = "wood" })
local leg = { Build.box(m, { name = "LegFrontLeft", from = {-3, 0, -1.6}, to = {-2.6, 2.7, -1.2}, color = "darkwood" }) }
local both = Build.mirror(leg, "X")
table.insert(both, leg[1])
Build.mirror(both, "Z")
Build.box(m, { name = "ApronFront", from = {-2.6, 2.2, -1.5}, to = {2.6, 2.7, -1.3}, color = "darkwood" })
Build.mirror({ m.ApronFront }, "Z")
return Build.finish(m)
```

## Car

```lua
local m = Build.model("Car", { replace = true })
Build.box(m, { name = "Body", from = {-3.5, 1.2, -7}, to = {3.5, 3.4, 7}, color = "red", material = "SmoothPlastic", reflectance = 0.1 })
Build.box(m, { name = "Cabin", from = {-3.2, 3.4, -2.5}, to = {3.2, 5.4, 3}, color = "red" })
Build.wedge(m, { name = "Windshield", size = {6.4, 2, 2}, base = {0, 3.4, -3.5}, color = "glass" })
Build.wedge(m, { name = "RearWindow", size = {6.4, 2, 2}, base = {0, 3.4, 4}, rot = {0, 180, 0}, color = "glass" })
Build.box(m, { name = "SideWindows", from = {-3.25, 3.7, -2.3}, to = {3.25, 5.1, 2.8}, color = "glass" })
local wheels = Build.group(m, "Wheels")
local left = {
	Build.cylinder(wheels, { name = "WheelFrontLeft", radius = 1.4, height = 1, axis = "X", base = {-3.2, 0, -4.5}, color = "rubber" }),
	Build.cylinder(wheels, { name = "HubFrontLeft", radius = 0.7, height = 1.1, axis = "X", base = {-3.2, 0.7, -4.5}, color = "metal" }),
	Build.cylinder(wheels, { name = "WheelBackLeft", radius = 1.4, height = 1, axis = "X", base = {-3.2, 0, 4.5}, color = "rubber" }),
	Build.cylinder(wheels, { name = "HubBackLeft", radius = 0.7, height = 1.1, axis = "X", base = {-3.2, 0.7, 4.5}, color = "metal" }),
	Build.box(m, { name = "HeadlightLeft", from = {-2.9, 2.4, -7.1}, to = {-1.7, 3, -6.95}, color = "lamp" }),
	Build.box(m, { name = "TaillightLeft", from = {-3, 2.5, 6.95}, to = {-1.9, 3, 7.1}, color = "red", material = "Neon" }),
	Build.box(m, { name = "MirrorLeft", from = {-3.8, 4, -2.4}, to = {-3.2, 4.4, -2}, color = "black" }),
}
Build.mirror(left, "X")
Build.box(m, { name = "BumperFront", from = {-3.6, 1, -7.4}, to = {3.6, 1.8, -6.9}, color = "darkmetal" })
Build.box(m, { name = "BumperBack", from = {-3.6, 1, 6.9}, to = {3.6, 1.8, 7.4}, color = "darkmetal" })
Build.box(m, { name = "Grille", from = {-1.4, 2.2, -7.1}, to = {1.4, 3, -6.95}, color = "black" })
return Build.finish(m)
```

## Street lamp

```lua
local m = Build.model("StreetLamp", { replace = true })
Build.cylinder(m, { name = "Base", radius = 0.9, height = 1, base = {0, 0, 0}, color = "darkmetal" })
Build.cylinder(m, { name = "Pole", radius = 0.25, height = 15, base = {0, 1, 0}, color = "darkmetal" })
Build.beam(m, {0, 15.5, 0}, {3.5, 15.5, 0}, { name = "Arm", thickness = 0.3, color = "darkmetal" })
Build.box(m, { name = "Housing", from = {2.6, 14.6, -0.7}, to = {4.4, 15.4, 0.7}, color = "darkmetal" })
local bulb = Build.box(m, { name = "Bulb", from = {2.9, 14.3, -0.45}, to = {4.1, 14.6, 0.45}, color = "lamp" })
Build.light(bulb, { range = 35, brightness = 2 })
return Build.finish(m)
```

## Fence (straight run)

```lua
local m = Build.model("Fence", { replace = true })
local length = 24
for i, x in ipairs({ -12, -6, 0, 6, 12 }) do
	Build.box(m, { name = "Post" .. i, from = {x - 0.25, 0, -0.25}, to = {x + 0.25, 4, 0.25}, color = "darkwood" })
	Build.box(m, { name = "PostCap" .. i, from = {x - 0.35, 4, -0.35}, to = {x + 0.35, 4.2, 0.35}, color = "darkwood" })
end
for i, y in ipairs({ 1.2, 3 }) do
	Build.box(m, { name = "Rail" .. i, from = {-length / 2, y, -0.1}, to = {length / 2, y + 0.35, 0.1}, color = "wood" })
end
return Build.finish(m)
```

## Foot bridge (planks with gaps)

```lua
local m = Build.model("FootBridge", { replace = true })
local length, width = 30, 7
local stringers = { Build.box(m, { name = "StringerLeft", from = {-3, 0, -length / 2}, to = {-2.4, 0.8, length / 2}, color = "darkwood" }) }
for i = 0, math.floor(length / 1.1) - 1 do
	local z = -length / 2 + i * 1.1
	Build.box(m, { name = "Plank" .. i + 1, from = {-width / 2, 0.8, z}, to = {width / 2, 1.1, z + 1}, color = if i % 3 == 0 then "wood" else "plank" })
end
for i = 0, length / 5 do
	local z = -length / 2 + i * 5
	table.insert(stringers, Build.box(m, { name = "PostLeft" .. i + 1, from = {-width / 2, 0.8, z - 0.2}, to = {-width / 2 + 0.4, 4.6, z + 0.2}, color = "darkwood" }))
end
table.insert(stringers, Build.box(m, { name = "HandrailLeft", from = {-width / 2 - 0.05, 4.4, -length / 2 - 0.2}, to = {-width / 2 + 0.45, 4.7, length / 2 + 0.2}, color = "wood" }))
Build.mirror(stringers, "X")
return Build.finish(m)
```

## Rock cluster

```lua
local m = Build.model("Rocks", { replace = true })
Build.part(m, { name = "RockBig", size = {6, 4, 5}, base = {0, -0.5, 0}, rot = {8, 20, -6}, color = "stone" })
Build.part(m, { name = "RockTop", size = {3.5, 2.5, 3}, base = {0.5, 2.6, 0.3}, rot = {-12, 50, 10}, color = "darkstone" })
Build.wedge(m, { name = "RockSlab", size = {4, 2, 3}, base = {-3.5, -0.3, 1}, rot = {0, -30, 5}, color = "stone" })
Build.part(m, { name = "RockSmall", size = {2, 1.5, 2}, base = {3.8, -0.2, -1.5}, rot = {10, 35, 0}, color = "darkstone" })
return Build.finish(m)
```

## Crate

```lua
local m = Build.model("Crate", { replace = true })
Build.box(m, { name = "Box", from = {-1.5, 0, -1.5}, to = {1.5, 3, 1.5}, color = "plank" })
local edges = {}
for _, x in ipairs({ -1.55, 1.25 }) do for _, z in ipairs({ -1.55, 1.25 }) do
	table.insert(edges, Build.box(m, { name = "EdgePost", from = {x, 0, z}, to = {x + 0.3, 3, z + 0.3}, color = "darkwood" }))
end end
Build.box(m, { name = "BandTop", from = {-1.55, 2.7, -1.55}, to = {1.55, 3.05, 1.55}, color = "darkwood" })
Build.box(m, { name = "BandBottom", from = {-1.55, 0, -1.55}, to = {1.55, 0.35, 1.55}, color = "darkwood" })
Build.beam(m, {-1.45, 0.35, -1.6}, {1.45, 2.7, -1.6}, { name = "BraceFront", thickness = 0.25, depth = 0.25, color = "darkwood" })
return Build.finish(m)
```
