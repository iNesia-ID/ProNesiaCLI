# Real-world scale in studs

Only for requests with no reference image and no size given. With a picture, measure the proportions from the picture instead.

1 stud ≈ 0.28 m (28 cm). 1 m ≈ 3.6 studs. Roblox characters (R15) are ~5 studs tall, shoulders ~2 wide.
Build to these sizes, then exaggerate key features by 10-20 % for a stylised look. Sizes are {width, height, depth}.

## People & doors

| Thing | Size (studs) | Notes |
|---|---|---|
| Player | 2 x 5 x 1 | eye height ≈ 4.5 |
| Door | opening 4 x 8 (Build.walls default) | panel 0.2 thick fills the opening exactly |
| Double door | 7-8 x 8 | |
| Window | opening 4 x 4, sill 3 (default) | 3-6 wide; glass fills the opening |
| Room ceiling | 10-12 high | floor slab 0.5 thick |
| Wall thickness | 0.5 (always) | floor/ceiling slabs 0.5 too |
| Stair step | rise 1, run 1.5, width 4-6 | 7-12 steps per floor |
| Ladder | 2 wide, rungs every 1 | |
| Handrail | height 3.5, rail 0.2-0.3 | |

## Furniture

| Thing | Size | Notes |
|---|---|---|
| Chair | seat 2 x 0.3 x 2 at y = 2; back to y = 4.5 | legs 0.25-0.3 thick |
| Table | top 6 x 0.3 x 3.5 at y = 3 | dining table seats 4-6 |
| Desk | 5 x 3 x 2.5 | |
| Bed (single) | 3.5 x 2 x 7 | headboard to y = 4 |
| Sofa | 7 x 3 x 3 | seat at 1.5, back to 3 |
| Shelf / bookcase | 4 x 7 x 1.2 | shelves every 1.5 |
| Kitchen counter | depth 2.2, height 3.2 | |
| Fridge | 3 x 6.5 x 2.5 | |
| TV | 5 x 3 x 0.3 | on a stand at y = 2.5 |
| Lamp (floor) | pole 0.2, height 6, shade Ø 1.5 | |
| Crate | 3 x 3 x 3 | barrels Ø 2.5, h 3.5 |

## Buildings & city

| Thing | Size | Notes |
|---|---|---|
| Small house | 24 x 12 (walls) x 20, roof +6-8 | one door, 4-6 windows |
| Shop | 30 x 14 x 24 | big front windows, awning |
| Apartment floor | 12 high | |
| Garage door | 10 x 9 | |
| Fence | posts 0.4-0.5, height 3.5-4, every 4-6 | 2-3 rails or pickets |
| Wall (castle) | 3-4 thick, 20-30 high | crenellations 2 x 2 every 4 |
| Road lane | 12-14 wide | sidewalk 6-8, curb 0.5 high |
| Street lamp | 14-18 high, arm 3-4 | lamp at the top, PointLight range 30-40 |
| Bench | 6 x 1.8 (seat) x 1.8, back to 3.5 | |
| Traffic light | 12-14 high | |
| Bridge (foot) | 6-8 wide, rails 3.5 | planks 1 wide with 0.1 gaps |

## Nature

| Thing | Size | Notes |
|---|---|---|
| Grass tuft | 1-2 | |
| Bush | Ø 3-6 | 2-4 overlapping balls |
| Small tree | trunk Ø 1.2, 10-14 tall | canopy Ø 8-10 |
| Large tree | trunk Ø 2-3, 20-30 tall | canopy Ø 14-20, branches 0.6-1 |
| Pine | trunk Ø 1.2, 18-25 | 3-5 stacked cones (cylinders/wedges) shrinking upward |
| Rock | 2-8 | 3-6 rotated boxes/wedges, slate/stone, 2 tones |
| Boulder | 8-15 | |
| Pond | water 0.5 below ground edge | rim of rocks/sand |

## Vehicles & objects

| Thing | Size | Notes |
|---|---|---|
| Car | 7 x 5 x 14 | wheels Ø 2.6-3, width 1, body bottom at y ≈ 1.2 |
| Truck | 8 x 8 x 22 | |
| Bus | 9 x 10 x 34 | |
| Bike | 1 x 3.5 x 6 | wheels Ø 2.4 |
| Boat (small) | 6 x 3 x 14 | |
| Plane (small) | wingspan 36, length 28 | |
| Sword | 0.3 x 4.5 x 0.8 | handle 1-1.2 |
| Gun (held) | 0.4 x 1 x 2.5-4 | |
| Coin | Ø 1, thickness 0.2 | |
| Chest | 3 x 2.5 x 2 | |

## Quick sanity checks

- Can a 5-stud player walk through every door and under every ceiling?
- Does a chair seat sit at ~2 and a table top at ~3?
- Are wheels round, touching the ground (bottom at y = 0) and fully under the body?
- Does the model sit on the ground (report: bottom at y = 0 relative to terrain)?
