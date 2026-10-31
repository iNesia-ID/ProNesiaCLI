---
name: roblox-animation
description: Use for ProNesia animation work: full native Nesia Animator in Animate, KeyframeSequence AI construction.
---

# Animation in ProNesia

Animate is the complete native Nesia workspace from the supplied v36000 artifact.

For native work use anim_nesia:
1. operation open initializes the native editor directly. This package has no activation window.
2. operation status returns native project/frame/FPS, window/modal and action names with enabled state. If loaded=false, open first.
3. operation action delegates to a returned action name, using the current native selection/project. Start with OpenAddItem, OpenImport or other enabled dialog actions for interactive workflows. JSON data is passed as the native action argument; do not guess internal Instance arguments.
4. Respect disabled actions and existing modal/save prompts. A successful dispatch does not mean a save/export dialog was completed. Check status and report honestly.
5. operation open accepts data JSON {"window":"CharacterInserter"} or {"window":"Welder"} for the native utilities.

For AI rig animation use anim_rig first, then anim_build. Rotation is degrees in character space at each joint; position is studs. R15/R6/custom names come from anim_rig. anim_build saves a KeyframeSequence and imports it through native AddItems/Import with native Undo/Redo; the rig must satisfy Nesia's PrimaryPart/root requirements. If a modal blocks opening, finish that flow before claiming import completed.

anim_build JSON: name,length seconds,fps1..240,loop,priority,keyframes:[{time,easing,direction,params,poses:{joint:{rotation:[x,y,z],position:[x,y,z],easing,direction,params}}}],markers:[{time,name,value}]. Styles Linear,Constant,Sine,Quad,Cubic,Quart,Quint,Sextic,Expo,Circ,Back,Elastic,Bounce; directions In,Out,InOut,OutIn. params uses Overshoot,Amplitude,Period.


See ANIMATION-CHANGES.md for current integration and validation. Never claim every action or all Studio/plugin combinations were interactively verified.
