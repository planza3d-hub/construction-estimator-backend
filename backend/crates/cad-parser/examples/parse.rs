//! Dev tool: `cargo run -p cad-parser --example parse -- <file.pdf|dxf> [out.json]`
//! Prints a per-floor summary (rooms with areas) and optionally writes the plans as JSON.
use cad_parser::{ImportOptions, PdfImport, import_dxf_all, import_pdf, is_pdf};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let path = args.get(1).expect("usage: parse <file> [out.json]");
    let bytes = std::fs::read(path).expect("read file");
    let opts = ImportOptions { name: "Plan".into(), levels: 1, ..Default::default() };
    let plans = if is_pdf(&bytes) {
        match import_pdf(&bytes, &opts).expect("import") {
            PdfImport::Vector(v) => v,
            PdfImport::Raster { page, .. } => {
                println!("raster page {page}: nothing to read");
                return;
            }
        }
    } else {
        import_dxf_all(&bytes, &opts).expect("import")
    };
    for (p, _) in &plans {
        println!("== {} : {} rooms, {} walls, {} openings", p.name, p.rooms.len(), p.walls.len(), p.openings.len());
        for r in &p.rooms {
            let a = r.area();
            println!("   {:<28?} {:<28} {:>7.2} m2", r.kind, r.name, a);
        }
    }
    if let Some(out) = args.get(2) {
        let v: Vec<_> = plans.iter().map(|(p, _)| p).collect();
        std::fs::write(out, serde_json::to_string_pretty(&v).unwrap()).unwrap();
    }
}
