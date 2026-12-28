//! A level to play in: `levels/Training.pak` and `.bin`, as small as the game
//! accepts it.

use crate::{hash, level::{BASE, archive, names}, zlib::pack};
use std::path::Path;

/// A property of an object in the level's list. The names and kinds are the
/// game's own; the file says where in the object each one lies.
#[derive(Clone)]
enum Value {
    Bool(bool), Int(i32), Float(f32), Crc(u32), Color(u32), Handle(u32),
    Vec3([f32; 3]), Matrix([f32; 16]), Text(&'static str),
    Handles(Vec<u32>),
}
use Value::*;
impl Value {
    fn kind(&self) -> &'static str {
        match self {
            Bool(_) => "bool", Int(_) => "int", Float(_) => "float", Crc(_) => "PblCRC", Color(_) => "PblColor", Handle(_) => "MgHandle",
            Vec3(_) => "pbl::Vector3", Matrix(_) => "pbl::Matrix4x4", Text(_) => "MgTemplateString",
            Handles(_) => "MgTemplateArrayT<MgHandle>",
        }
    }
    /// Bytes at the property's own place, and what follows after all of them.
    fn bytes(&self) -> (Vec<u8>, Vec<u8>) {
        let words = |w: &[u32]| (bytes(w), vec![]);
        match self {
            Bool(v) => (vec![*v as u8], vec![]),
            Int(v) => words(&[*v as u32]),
            Float(v) => words(&[v.to_bits()]),
            Crc(v) | Color(v) | Handle(v) => words(&[*v]),
            Vec3(v) => words(&[v[0].to_bits(), v[1].to_bits(), v[2].to_bits(), 0]),
            Matrix(v) => words(&v.map(f32::to_bits)),
            Text(v) => ((v.len() as u32).to_le_bytes().to_vec(), [v.as_bytes(), &[0]].concat()),
            Handles(v) => ((v.len() as u32).to_le_bytes().to_vec(), bytes(v)),
        }
    }
}

/// The level's own list of objects ("level" in the archive).
#[derive(Default)]
struct Objects { kinds: Vec<(u32, Vec<[u32; 3]>)>, records: Vec<u8>, count: u32 }
impl Objects {
    /// Adds an object to a layer (0: always there). Objects of one type must
    /// have the same properties, so others get a type of their own, which names
    /// the class in `Factory`.
    fn add(&mut self, layer: u32, class: &'static str, guid: u32, properties: &[(&str, Value)]) {
        let mut all = vec![("GUID", Handle(guid))];
        all.extend_from_slice(properties);
        let mut name = class.to_string();
        let mut n = 1;
        let data = loop {
            let (fields, data) = place(&all);
            match self.kinds.iter().find(|k| k.0 == hash(&name)) {
                None => { self.kinds.push((hash(&name), fields)); break data; }
                Some(k) if k.1 == fields => break data,
                Some(_) => {
                    n += 1;
                    name = format!("{class}_{n}");
                    if n == 2 { all.push(("Factory", Text(class))); }
                }
            }
        };
        self.records.extend(bytes(&[layer, hash(&name), data.len() as u32, 0]));
        self.records.extend(data);
        self.count += 1;
    }
    fn file(&self) -> Vec<u8> {
        let mut kinds = Vec::new();
        for (name, fields) in &self.kinds {
            kinds.extend([*name, fields.len() as u32, 0]);
            kinds.extend(fields.iter().flatten());
        }
        let mut file = bytes(&[0x4d41_4704, self.kinds.len() as u32, 0x20, self.count, 0, 0, 0, 0]);
        file.extend(bytes(&kinds));
        file.resize(file.len().next_multiple_of(16), 0);
        let at = file.len() as u32;
        file[0x10..0x14].copy_from_slice(&at.to_le_bytes());
        file.extend(&self.records);
        file
    }
}
/// Gives every property its place: heads first, lists and texts behind them.
fn place(all: &[(&str, Value)]) -> (Vec<[u32; 3]>, Vec<u8>) {
    let (mut fields, mut data, mut tails) = (Vec::new(), Vec::new(), Vec::new());
    for (name, v) in all {
        let (head, tail) = v.bytes();
        data.resize(data.len().next_multiple_of(match head.len() { 1 => 1, 4 => 4, _ => 16 }), 0);
        fields.push([hash(name), hash(v.kind()), data.len() as u32]);
        if !tail.is_empty() { tails.push((data.len(), tail)); }
        data.extend(head);
    }
    for (head, tail) in tails {
        data.resize(data.len().next_multiple_of(16), 0);
        let away = (data.len() - head - 4) as u16;
        data[head + 2..head + 4].copy_from_slice(&away.to_le_bytes());
        data.extend(tail);
    }
    data.resize(data.len().next_multiple_of(16), 0);
    (fields, data)
}

const MODE: u32 = 0x1000;
const TEAM: i32 = 1;

/// `straight`: a mission that starts without the choice of a class. Nobody appears
/// then, but the HUD goes from its black start straight to the picture for play.
fn objects(straight: bool) -> Objects {
    let mut o = Objects::default();
    let mode = hash("goodcampaign");
    let at = |x: f32, y: f32, z: f32| Matrix([1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., x, y, z, 1.]);
    o.add(0, "templateLevel", 0x2000, &[("ClearColor", Color(0xff40_80c0)), ("DrawDistance", Float(1000.0)), ("Layers", Handles(vec![]))]);
    // The player chooses the class: with AutoSelectClass the game closes its own
    // selection before that has fully opened, and the keys stay blocked for good.
    o.add(0, "gamemode", MODE, &[("ModeName", Text("goodcampaign")), ("Mode", Crc(mode)), ("UsesAI", Bool(false)),
        ("AutoSelectSpawnPoint", Bool(true)), ("AutoSelectClass", Bool(false)), ("Layers", Handles(vec![]))]);
    // Flat ground, 200 x 200, top at height 0; its shape is the mesh of that name.
    o.add(0, "collision", GROUND, &[("WorldTransform", at(0., -1., 0.)), ("CollideWithEnvironment", Bool(true)), ("CollideWithProp", Bool(true)),
        ("CollideWithProjectile", Bool(true)), ("CollideWithCharacter", Bool(true)), ("CollideWithPlayer", Bool(true))]);
    o.add(0, "Prop", 0x3002, &[("WorldTransform", at(0., 0., 0.)), ("Mesh", Crc(hash("testground")))]);
    o.add(0, "light_point", 0x3001, &[("WorldTransform", at(2., 3., 0.)), ("Color", Color(0xffff_c080)), ("ColorScale", Float(1.)), ("Radius", Float(20.)),
        ("AffectStatic", Bool(true)), ("AffectDynamic", Bool(true))]);
    // The player's side: where it appears, and as what.
    o.add(0, "creature", 0x4000, &[("CreateOnLoad", Bool(false)), ("Team", Int(TEAM)), ("Health", Float(100.)), ("MaxHealth", Float(100.)),
        ("IsStd_Humanoid", Bool(true)), ("PhysicsController", Crc(hash("biped"))), ("Mass", Float(80.)), ("Mesh", Crc(hash("testbody"))),
        ("AnimationScript", Text("TestAnim")), ("InputEventScript", Text("TestInput")), ("CameraScript", Text("TestCam")), ("GameModeMask", Int(-1)),
        ("CameraDefintion", Handle(0x4010))]);
    // Where the camera is as long as nobody plays. Without it the game takes its free camera and keeps it.
    o.add(0, "demo_camera", 0x4015, &[("WorldTransform", at(0., 5., -20.))]);
    // The camera that follows it: a list of modes, what a mode is, and its kind with the numbers.
    o.add(0, "templateCameraDefinition", 0x4010, &[("CamModes", Handles(vec![0x4011, 0x4012]))]);
    o.add(0, "templateCameraMode", 0x4011, &[("ModeName", Crc(hash("Default"))), ("CamMode", Handle(0x4013))]);
    o.add(0, "templateCameraMode", 0x4012, &[("ModeName", Crc(hash("Spectator"))), ("CamMode", Handle(0x4013))]);
    o.add(0, "templateCamera", 0x4013, &[("CamType", Handle(0x4014)), ("FOV", Float(60.))]);
    o.add(0, "templateCameraType", 0x4014, &[("TypeName", Crc(hash("CreatureCam"))), ("TargetOffset", Vec3([0., 1.5, 0.])),
        ("InnerRadius", Float(3.)), ("OuterRadius", Float(5.)), ("MinAngle", Float(-30.)), ("MaxAngle", Float(60.)), ("RotationSpeed", Float(120.)),
        ("TiltSpeed", Float(60.)), ("MouseScale", Float(1.)), ("DefaultElevation", Float(15.))]);
    o.add(0, "templateCharacter", 0x4001, &[("CreatureClass", Crc(hash("warrior"))), ("CarouselIdle", Crc(hash("testidle"))), ("CreaturePrototype", Handle(0x4000))]);
    o.add(0, "templateClassLimit", 0x4002, &[("CharacterClass", Handle(0x4001)), ("Min", Int(1)), ("Max", Int(8))]);
    o.add(0, "spawn_point", 0x4003, &[("WorldTransform", at(0., 1., 0.)), ("Team", Int(TEAM)), ("PriorityTeam1", Int(1)), ("PriorityTeam2", Int(0))]);
    // The campaign needs lives left. An object sends itself five when it is made.
    o.add(0, "output", 0x4006, &[("Output", Crc(hash("OnCreate"))), ("Target", Handle(0x4007)), ("Input", Crc(hash("AddPoints"))), ("Parameter", Text("5"))]);
    o.add(0, "LivesManager", 0x4007, &[("Active", Bool(true)), ("EnableEvents", Bool(true)), ("Outputs", Handles(vec![0x4006]))]);
    o.add(0, "manager_respawner", 0x4005, &[("Team1PlayerEmitter", Handle(if straight { 0 } else { 0x4004 })), ("Team2PlayerEmitter", Handle(0))]);
    o.add(0, "spawn_emitter", 0x4004, &[("WorldTransform", at(0., 1., 0.)), ("Team", Int(TEAM)), ("CreatureCount", Int(1)), ("Reinforcements", Int(100)),
        ("ActiveAtStart", Bool(true)), ("Points", Handles(vec![0x4003])), ("Classes", Handles(vec![0x4002]))]);
    // A crate that falls from 3 m, beside the way straight on. (Last, so that the others keep their places.)
    o.add(0, "Prop_Havok", 0x3003, &[("WorldTransform", at(3., 3., -3.)), ("Mesh", Crc(hash("testcrate"))), ("Mass", Float(20.))]);
    o
}

const GROUND: u32 = 0x3000;
/// The one bone of everything here, which stands for the whole creature.
const BONE: &str = "bone_globalsrt";

/// Block 1 of the file. Pointers in it are written as offsets from its start;
/// `moved` lists where they are, for the game to add the address of the block.
#[derive(Default)]
struct Block { bytes: Vec<u8>, moved: Vec<u32> }
impl Block {
    fn add(&mut self, bytes: &[u8]) -> u32 {
        self.bytes.resize(self.bytes.len().next_multiple_of(16), 0);
        let at = self.bytes.len() as u32;
        self.bytes.extend(bytes);
        at
    }
    /// Adds a record of numbers; those at the byte offsets `pointers` are places in the block.
    fn record(&mut self, words: &[u32], pointers: &[u32]) -> u32 {
        let at = self.add(&bytes(words));
        self.moved.extend(pointers.iter().filter(|&&p| words[p as usize / 4] != 0).map(|p| at + p));
        at
    }
}
fn set(record: &mut [u32], at: usize, values: &[f32]) {
    for (i, v) in values.iter().enumerate() { record[at / 4 + i] = v.to_bits(); }
}

/// A body for the physics with one shape: a box (half its size) or an upright
/// capsule (height of its two ends, radius).
fn body(b: &mut Block, kind: u32, mass: f32, form: Form) -> [u32; 0x1f] {
    let mut shape = [0u32; 0x50 / 4];
    set(&mut shape, 0x10, &[0., 0., 0., 1.]);
    match form {
        Form::Box(half) => { shape[0x20 / 4] = 1; set(&mut shape, 0x28, &half); }
        Form::Capsule(low, high, radius) => { shape[0x20 / 4] = 3; set(&mut shape, 0x28, &[0., low, 0., 0., high, 0., radius]); }
    }
    let shape = b.record(&shape, &[]);
    let mut body = [0u32; 0x1f];
    body[1] = kind;
    set(&mut body, 0x24, &[0., 0., 0., 1.]);
    for at in [0x34, 0x44, 0x54] { set(&mut body, at, &[mass]); }
    set(&mut body, 0x58, &[mass, 0.5, 0.05, 0., 0.05]); // mass, friction, bounce, damping of moving and turning
    body[0x6c / 4] = 1;
    body[0x70 / 4] = shape;
    body
}
enum Form { Box([f32; 3]), Capsule(f32, f32, f32) }
// What a body does: never moves, falls and can be pushed, is moved by the game,
// or is the shape of a walking creature.
const FIXED: u32 = 1;
const LOOSE: u32 = 2;
const LED: u32 = 3;
const WALKER: u32 = 5;

/// A box to look at: its middle and half its size.
type Seen = ([f32; 3], [f32; 3]);
/// Adds what is needed to see a mesh made of boxes: corners and triangles go
/// to `data`, which becomes the `.bin`; the records about them to the block.
fn look(b: &mut Block, data: &mut Vec<u8>, mesh: &mut [u32; 0x40], material: u32, boxes: &[Seen]) {
    let (mut corners, mut triangles) = (Vec::new(), Vec::new());
    for (i, (middle, half)) in boxes.iter().enumerate() {
        for c in 0..8 { corners.extend((0..3).map(|k| (middle[k] + if c >> k & 1 != 0 { half[k] } else { -half[k] }).to_bits())); }
        for [p, q, r, s] in [[0, 1, 3, 2], [4, 5, 7, 6], [0, 1, 5, 4], [2, 3, 7, 6], [0, 2, 6, 4], [1, 3, 7, 5]] {
            // Both ways round, so that every side can be seen from everywhere.
            triangles.extend([p, q, r, p, r, s, r, q, p, s, r, p].map(|n: u16| n + i as u16 * 8));
        }
    }
    let (corners, count) = (bytes(&corners), triangles.len() as u32);
    let triangles: Vec<u8> = triangles.into_iter().flat_map(u16::to_le_bytes).collect();
    let vertices = b.record(&[0, corners.len() as u32, 0, data.len() as u32, 1, 0, 0], &[]);
    data.extend(&corners);
    let indices = b.record(&[0, triangles.len() as u32, 16, 0, data.len() as u32, 0], &[]);
    data.extend(&triangles);
    data.resize(data.len().next_multiple_of(16), 0);
    let mut part = [0u32; 0x164 / 4];
    (part[0], part[0x80 / 4], part[0xc0 / 4], part[0x100 / 4]) = (vertices, 12, corners.len() as u32, 1);
    (part[0x104 / 4], part[0x108 / 4], part[0x118 / 4], part[0x11c / 4]) = (indices, count, 2, count / 3);
    (part[0x124 / 4], part[0x160 / 4]) = (1, 0xff);
    // One part, tied to bone 0, at every level of detail.
    // Its bounds: middle, radius, half its size; for the mesh and for the part.
    let edge = |k: usize, side: f32| boxes.iter().map(|(m, h)| m[k] * side + h[k]).fold(f32::MIN, f32::max) * side;
    let half = [0, 1, 2].map(|k| (edge(k, 1.) - edge(k, -1.)) / 2.);
    let middle = [0, 1, 2].map(|k| (edge(k, 1.) + edge(k, -1.)) / 2.);
    let radius = half.iter().map(|h| h * h).sum::<f32>().sqrt();
    let bounds = [middle[0], middle[1], middle[2], radius, half[0], half[1], half[2], 0.];
    set(mesh, 0x10, &bounds);
    let (order, bounds) = (b.record(&[0], &[]), b.record(&bounds.map(f32::to_bits), &[]));
    for level in 0..4 { mesh[0x34 / 4 + level * 5..][..5].copy_from_slice(&[0, 1, 1, 1, 1]); }
    mesh[8 / 4] = b.record(&[material], &[0]);
    mesh[0xc / 4] = b.record(&part, &[0, 0x104]);
    (mesh[0x30 / 4], mesh[0x84 / 4], mesh[0xb4 / 4]) = (order, 1, bounds);
    (mesh[0xa4 / 4], mesh[0xa8 / 4]) = (b.record(&[vertices], &[0]), 1);
    (mesh[0xac / 4], mesh[0xb0 / 4]) = (b.record(&[indices], &[0]), 1);
    mesh[0xd0 / 4] = hash("testdata");
}
/// The `.bin` with one entry for the corners and triangles of all meshes.
fn bin(data: &[u8]) -> Vec<u8> {
    let packed = pack(data);
    let mut head = [0u32; 0x800 / 4];
    (head[0x14 / 4], head[0x18 / 4], head[0x20 / 4], head[0x24 / 4]) = (1, 0xb0, 1, 1);
    head[0xb0 / 4..][..4].copy_from_slice(&[hash("testdata"), 0x800, data.len() as u32, packed.len() as u32]);
    let mut file = bytes(&head);
    file.extend(packed);
    file.resize(file.len().next_multiple_of(0x800), 0);
    file
}

pub fn write(levels: &Path, straight: bool) -> std::io::Result<()> {
    let mut head = [0u32; 0x1d8 / 4];
    // Block 1: language object without texts, one game mode, meshes, the named files.
    let mut one = Block::default();
    one.add(&[0; 0x40]);
    head[0xfc / 4] = 1;
    head[0x160 / 4] = one.record(&[hash("goodcampaign"), MODE, hash("goodcampaign"), 0, 0, 0, 0, 0, 0], &[]);
    // Meshes: the ground (its body and its look are two), and the player. The game
    // turns the list of bodies into its own shapes; the meshes point into the same list.
    let bodies = [
        body(&mut one, FIXED, 0., Form::Box([100., 1., 100.])),
        body(&mut one, LED, 80., Form::Capsule(0.4, 1.4, 0.4)),
        body(&mut one, WALKER, 80., Form::Capsule(0.4, 1.4, 0.4)),
        body(&mut one, LOOSE, 20., Form::Box([0.5, 0.5, 0.5])),
    ];
    let named: [(String, u32, u32, &[Seen]); 4] = [
        (format!("Training_Collision_{GROUND}"), 0, 1, &[]),
        ("testbody".into(), 1, 2, &[([0., 0.9, 0.], [0.35, 0.9, 0.25]), ([0., 1.5, 0.35], [0.1, 0.1, 0.15])]),
        ("testground".into(), 0, 0, &[([0., -1., 0.], [100., 1., 100.])]),
        ("testcrate".into(), 3, 1, &[([0., 0., 0.], [0.5, 0.5, 0.5])]),
    ];
    let bones = one.record(&[hash(BONE)], &[]);
    let parents = one.record(&[!0], &[]);
    let mut rest = [0u32; 16];
    for i in 0..4 { rest[i * 5] = 1f32.to_bits(); }
    let rest = one.record(&rest, &[]);
    // The same bone for the animation library: its parent (none), its record,
    // its place at rest (position, rotation, size) and its name.
    let parent = one.record(&[0xffff], &[]);
    let bone = one.record(&[0, 0], &[]);
    let bone = one.record(&[bone], &[0]);
    let mut pose = [0u32; 12];
    set(&mut pose, 0x1c, &[1., 1., 1., 1., 1.]);
    let pose = one.record(&pose, &[]);
    let skeleton = one.record(&[0, parent, 1, bone, 1, pose, 1, 0, 0, 0, bones, 0], &[4, 0xc, 0x14, 0x28]);
    let list: Vec<u32> = bodies.iter().copied().flatten().collect();
    let list = one.record(&list, &(0..bodies.len() as u32).map(|i| i * 0x7c + 0x70).collect::<Vec<_>>());
    (head[0xd0 / 4], head[0x134 / 4]) = (bodies.len() as u32, list);
    let mut material = [0u32; 0x168 / 4]; // Without flags or textures; the shaders for that are in main.rs.
    material[0x15c / 4] = hash("testmaterial");
    let material = one.record(&material, &[]);
    (head[0xb8 / 4], head[0x11c / 4]) = (1, material);
    let (mut meshes, mut data) = (Vec::new(), Vec::new());
    for (name, first, count, boxes) in &named {
        let mut mesh = [0u32; 0x40];
        (mesh[0], mesh[1]) = (hash(name), !0);
        (mesh[0x88 / 4], mesh[0x8c / 4], mesh[0x90 / 4], mesh[0x94 / 4]) = (bones, parents, rest, 1);
        if *count != 0 { (mesh[0xe0 / 4], mesh[0xe4 / 4]) = (list + first * 0x7c, *count); }
        if !boxes.is_empty() { look(&mut one, &mut data, &mut mesh, material, boxes); }
        mesh[0xf0 / 4] = skeleton;
        meshes.extend(mesh);
    }
    let pointers: Vec<u32> = (0..named.len() as u32).flat_map(|i| [8, 0xc, 0x30, 0x88, 0x8c, 0x90, 0xa4, 0xac, 0xb4, 0xe0, 0xf0].map(|p| i * 0x100 + p)).collect();
    (head[0xb0 / 4], head[0x114 / 4]) = (named.len() as u32, one.record(&meshes, &pointers));
    // Animations: the entries stand here, their data in the named file: the
    // places of the bone in two frames, then its name. The bone stays where it is;
    // the creature walks because its animation script allows it.
    let mut entry = [0u32; 0x94 / 4];
    (entry[0], entry[1], entry[3]) = (hash("testidle"), !0, 0x70);
    (entry[0x10 / 4], entry[0x14 / 4], entry[0x18 / 4]) = (2, 1f32.to_bits(), 1); // Not compressed; seconds; bones.
    entry[0x28 / 4] = 2; // Places of the bones, for all frames.
    (entry[0x7c / 4], entry[0x80 / 4]) = (0x60, 1); // Names of the bones.
    (head[0xe8 / 4], head[0x14c / 4]) = (1, one.record(&entry, &[]));
    let mut frames = [0u32; 0x70 / 4];
    for frame in [0, 0x30] { set(&mut frames, frame + 0x1c, &[1., 1., 1., 1., 1.]); }
    frames[0x60 / 4] = hash(BONE);
    head[0x28 / 4] = one.add(&archive(&[
        ("MgBase.lua", BASE.into()),
        ("CAM_StateMachine.lua", names(include_str!("../data/camera.lua")).into()),
        ("TestAnim.lua", names(include_str!("../data/animation.lua")).into()),
        ("TestCam.lua", include_str!("../data/creature-camera.lua").into()),
        ("TestInput.lua", include_str!("../data/input.lua").into()),
        ("AlbertusMT_14.dat", font()),
        ("animations", bytes(&frames)),
        ("level", objects(straight).file()),
    ]));
    // Block 2: an archive without files, then the places of the pointers.
    let mut two = vec![0u8; 0x40];
    head[0x1d0 / 4] = one.moved.len() as u32;
    head[0x1d4 / 4] = two.len() as u32;
    two.extend(bytes(&one.moved));
    let start = 0x800;
    head[0x1c / 4] = start;
    // Both blocks are packed: place, size, packed size.
    let (packed1, packed2) = (pack(&one.bytes), pack(&two));
    (head[0x20 / 4], head[0x24 / 4]) = (one.bytes.len() as u32, packed1.len() as u32);
    (head[0x2c / 4], head[0x30 / 4], head[0x34 / 4]) = (start + packed1.len() as u32, two.len() as u32, packed2.len() as u32);

    let mut file = bytes(&head);
    file.resize(start as usize, 0);
    file.extend(packed1);
    file.extend(packed2);
    file.resize(file.len().next_multiple_of(0x800), 0);
    std::fs::write(levels.join("Training.pak"), file)?;
    std::fs::write(levels.join("Training.bin"), bin(&data))
}

/// A font for the engine's own texts, one empty sign for all letters. The
/// numbers have their highest byte first.
fn font() -> Vec<u8> {
    let mut f = bytes(&[0, 14f32.to_bits().swap_bytes(), 0, 0, 14f32.to_bits().swap_bytes()]);
    f.extend(127u16.to_be_bytes());
    f.resize(f.len() + 128 * 2, 0);
    f.extend(1u32.to_be_bytes());
    f.extend([0u16, 0, 8, 14, 0, 8, 8, 0].iter().flat_map(|n| n.to_be_bytes()));
    f
}
fn bytes(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}
