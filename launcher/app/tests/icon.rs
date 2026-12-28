//! Keeps app/icon.ico the same as the drawing in the program. After a change of
//! the drawing: LAUNCHER_ICON=1 cargo test --test icon

#[test]
fn the_icon_file_is_the_drawing() {
    let sizes = [16u32, 20, 24, 32, 40, 48, 64, 256];
    let pictures: Vec<Vec<u8>> = sizes.iter().map(|&s| {
        let mut file = vec![];
        let mut e = png::Encoder::new(&mut file, s, s);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        e.write_header().unwrap().write_image_data(&launcher::art::icon(s)).unwrap();
        file
    }).collect();
    let mut ico = vec![0u8, 0, 1, 0, sizes.len() as u8, 0];
    let mut at = 6 + 16 * sizes.len();
    for (s, p) in sizes.iter().zip(&pictures) {
        ico.extend([*s as u8, *s as u8, 0, 0, 1, 0, 32, 0]);
        ico.extend((p.len() as u32).to_le_bytes());
        ico.extend((at as u32).to_le_bytes());
        at += p.len();
    }
    for p in &pictures { ico.extend(p); }
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/icon.ico");
    if std::env::var_os("LAUNCHER_ICON").is_some() { std::fs::write(path, &ico).unwrap(); }
    assert!(std::fs::read(path).unwrap_or_default() == ico, "icon.ico is not up to date");
}
