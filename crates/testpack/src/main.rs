//! Writes stand-ins for some of the game's data files, so that tests can get
//! past start-up without them: shaders, and a first level that shows the logo
//! films.

mod flash;
mod level;
mod world;
mod zlib;

use std::ffi::{CString, c_void};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryA(n: *const i8) -> *mut c_void;
    fn GetProcAddress(m: *mut c_void, n: *const i8) -> *mut c_void;
}
type Compile = unsafe extern "system" fn(*const u8, usize, *const i8, *const c_void, *const c_void, *const i8, *const i8, u32, u32, *mut *mut Blob, *mut *mut Blob) -> i32;
#[repr(C)]
struct Blob { table: *const BlobTable }
#[repr(C)]
struct BlobTable { _unknown: [usize; 3], data: unsafe extern "system" fn(*mut Blob) -> *const u8, size: unsafe extern "system" fn(*mut Blob) -> usize }

const SOURCE: &str = include_str!("pack.hlsl");

fn compile(function: &str, profile: &str) -> Vec<u8> {
    unsafe {
        let m = LoadLibraryA(c"d3dcompiler_47.dll".as_ptr());
        assert!(!m.is_null(), "d3dcompiler_47.dll is part of Windows");
        let f: Compile = std::mem::transmute(GetProcAddress(m, c"D3DCompile".as_ptr()));
        let (name, target) = (CString::new(function).unwrap(), CString::new(profile).unwrap());
        let (mut code, mut errors) = (std::ptr::null_mut(), std::ptr::null_mut());
        let r = f(SOURCE.as_ptr(), SOURCE.len(), std::ptr::null(), std::ptr::null(), std::ptr::null(), name.as_ptr(), target.as_ptr(), 0, 0, &mut code, &mut errors);
        let bytes = |b: *mut Blob| std::slice::from_raw_parts(((*(*b).table).data)(b), ((*(*b).table).size)(b)).to_vec();
        if r != 0 { panic!("{function}: {}", if errors.is_null() { format!("{r:#x}") } else { String::from_utf8_lossy(&bytes(errors)).into_owned() }); }
        bytes(code)
    }
}

/// The game's hash of a shader's name: CRC-32, highest bit first, lower case.
fn hash(name: &str) -> u32 {
    !name.to_ascii_lowercase().bytes().fold(!0, step)
}
fn step(mut c: u32, b: u8) -> u32 {
    c ^= (b as u32) << 24;
    for _ in 0..8 { c = c << 1 ^ if c >> 31 != 0 { 0x04c1_1db7 } else { 0 }; }
    c
}

struct Entry { hash: u32, key: u32, flags: u32, function: &'static str }

fn main() -> std::io::Result<()> {
    let folder = std::path::PathBuf::from(std::env::args_os().nth(1).expect("usage: conquest-testpack <folder to write to> [straight]"));
    // "straight": the level starts without the choice of a class.
    let straight = std::env::args().nth(2).is_some_and(|a| a == "straight");
    level::write(&folder, straight)?;
    flash::write(&folder)?;
    let out = folder.join("Shaders_PC_generic.bin");
    assert_eq!(hash("MgFP_ToneMap"), 0xcdf1_fe3a);
    let own = |hash: u32, flags: u32, function| Entry { hash, key: hash, flags, function };
    const V: u32 = 0x0100_0000; // Loaded at start.
    const P: u32 = 0x0008_0000;
    let mut vs = vec![
        Entry { hash: 1, key: 0, flags: V | 0x4000, function: "vs_quad" },
        Entry { hash: 2, key: 0x803, flags: V, function: "vs_quad" },
        Entry { hash: 3, key: 0x1803, flags: V, function: "vs_quad" },
        own(0x4855_bce1, V, "vs_quad"),
        // The stand-in level: a material without flags, and the same for its depth only.
        Entry { hash: 10, key: 0, flags: V, function: "vs_world" },
        Entry { hash: 11, key: 0x2_0000, flags: V, function: "vs_world" },
        own(hash("MgVP_Scaleform_StripVShaderText"), V, "vs_strip"),
        own(hash("MgVP_Scaleform_GlyphVShaderText"), V, "vs_glyph"),
        own(hash("MgVP_Scaleform_StripVShaderXY16iC32Text"), V, "vs_c32"),
        own(hash("MgVP_Scaleform_StripVShaderXY16iCF32Text"), V, "vs_cf32"),
        own(hash("MgVP_Scaleform_StripVShaderXY16iCF32_T2Text"), V, "vs_cf32t2"),
    ];
    let foliage = ["Mg_VP_Foliage_WPos_VtxAtm_inst", "Mg_VP_Foliage_Vd_WPos_VtxAtm_inst", "Mg_VP_Foliage_Mesh_Vd_WPos_VtxAtm_inst"].map(hash);
    vs.extend([0x6a09_f0cb, 0x0ec3_001d, 0x28ab_bdc0, 0xb0f4_3c3d, 0x6db3_8471, 0xb973_e7a9].into_iter().chain(foliage).map(|h| own(h, V, "vs_hide")));
    let filters = ["MgFP_SimpleSampler", "MgFP_HDR_Filtered_Sampler", "MgFP_Downsample_4x4", "MgFP_DepthDownSample_NODEPTH", "MgFP_DepthDownSample_DF24_FETCH1", "MgFP_DepthDownSample_DF24_FETCH4",
        "MgFP_DepthDownSample_RAWZ", "MgFP_DepthDownSample_INTZ", "MgFP_DepthDownSample_R32F", "MgFP_HDR_DownsampleLumPass_hwfilter", "MgFP_HDR_DownsampleLumPass_swfilter", "MgFP_HDR_Adapted_Lum",
        "MgFP_HDR_Bright_Pass_Filter_hwfilter", "MgFP_HDR_Bright_Pass_Filter_swfilter", "MgFP_HDR_Blur", "MgFP_HDR_Combine_Bloom", "MgFP_ToneMap"];
    let mut ps: Vec<Entry> = filters.iter().map(|n| own(hash(n), P, "ps_copy")).collect();
    ps.extend([(4, 0x80), (5, 0x180)].map(|(hash, key)| Entry { hash, key, flags: P | 0x8000_0000, function: "ps_copy" }));
    ps.extend([(6, 0x2_0180), (7, 0x2_01a0), (8, 0x2_0190), (9, 0x2_01b0)].map(|(hash, key)| Entry { hash, key, flags: P, function: "ps_none" }));
    ps.push(own(0x0bbe_b16f, P, "ps_movie"));
    ps.extend([(12, 0), (13, 0x200_0000)].map(|(hash, key)| Entry { hash, key, flags: P, function: "ps_world" }));
    let materials = [0x76c1_b406, 0x25d8_d94a, 0xa45f_2a5b, 0x2f50_bcb0, 0x9cca_b54a, 0x1dad_633f, 0x9ac4_0417, 0x7ce9_a2df, hash("Mg_FP_Foliage_WPos_VtxAtm"), hash("Mg_FP_Foliage_Mesh_WPos_VtxAtm")];
    ps.extend(materials.map(|h| own(h, P, "ps_black")));

    let (mut table, mut code) = (Vec::new(), Vec::new());
    for (e, profile) in vs.iter().map(|e| (e, "vs_3_0")).chain(ps.iter().map(|e| (e, "ps_3_0"))) {
        for v in [e.hash, code.len() as u32, e.key, e.flags] { table.extend(v.to_le_bytes()); }
        code.extend(compile(e.function, profile));
    }
    let start = 0x20 + table.len() as u32;
    let mut file = Vec::new();
    for v in [1, vs.len() as u32, ps.len() as u32, 0, 0, 0, start, code.len() as u32] { file.extend(v.to_le_bytes()); }
    file.extend(table);
    file.extend(code);
    std::fs::write(&out, &file)?;
    println!("{}: {} vertex and {} pixel shaders, {} bytes", out.display(), vs.len(), ps.len(), file.len());
    Ok(())
}
