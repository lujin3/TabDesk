use std::io::Write;
use std::path::PathBuf;

/// 把 assets/icon.svg 渲染成多尺寸 ICO（PNG 条目），供 Windows exe 图标用。
/// 仓库里只存 SVG 源文件，ico 构建时生成。
fn generate_ico() -> PathBuf {
    let svg = std::fs::read("assets/icon.svg").expect("read assets/icon.svg");
    let tree = resvg::usvg::Tree::from_data(&svg, &resvg::usvg::Options::default())
        .expect("parse assets/icon.svg");
    let sizes = [16u32, 24, 32, 48, 64, 128, 256];
    let mut pngs: Vec<Vec<u8>> = Vec::new();
    for size in sizes {
        let mut pixmap = resvg::tiny_skia::Pixmap::new(size, size).expect("pixmap");
        let scale = size as f32 / tree.size().width();
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::from_scale(scale, scale),
            &mut pixmap.as_mut(),
        );
        pngs.push(pixmap.encode_png().expect("encode png"));
    }
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR")).join("icon.ico");
    let mut file = std::fs::File::create(&out).expect("create icon.ico");
    // ICONDIR + ICONDIRENTRY[] + PNG 数据
    file.write_all(&0u16.to_le_bytes()).unwrap();
    file.write_all(&1u16.to_le_bytes()).unwrap();
    file.write_all(&(sizes.len() as u16).to_le_bytes()).unwrap();
    let mut offset = 6 + 16 * sizes.len() as u32;
    for (size, png) in sizes.iter().zip(&pngs) {
        let dim = if *size == 256 { 0u8 } else { *size as u8 };
        file.write_all(&[dim, dim, 0, 0]).unwrap();
        file.write_all(&1u16.to_le_bytes()).unwrap();
        file.write_all(&32u16.to_le_bytes()).unwrap();
        file.write_all(&(png.len() as u32).to_le_bytes()).unwrap();
        file.write_all(&offset.to_le_bytes()).unwrap();
        offset += png.len() as u32;
    }
    for png in &pngs {
        file.write_all(png).unwrap();
    }
    out
}

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.svg");
    // Slint 界面定义编译成 Rust 代码（src/main.rs 里 include_modules!）。
    slint_build::compile("ui/app.slint").expect("compile ui/app.slint");
    let ico = generate_ico();

    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set("ProductName", "TabDesk")
            .set(
                "FileDescription",
                "TabDesk - multi-tab remote desktop manager",
            )
            .set("CompanyName", "lujin3")
            .set("LegalCopyright", "Copyright (c) lujin3")
            .set("OriginalFilename", "tabdesk.exe")
            .set_icon(ico.to_str().expect("ico path utf8"));
        if let Err(e) = res.compile() {
            println!("cargo:warning=winresource compile failed: {e}");
        }
    }
    #[cfg(not(windows))]
    let _ = ico;
}
