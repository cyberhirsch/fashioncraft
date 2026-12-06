//! A CPU-only frontend; never imports eframe/wgpu or opens a window.
use clap::{Parser, Subcommand};
#[path = "../atelier/tour_steps.rs"]
#[allow(dead_code)]
mod tour_steps;
use fashioncraft::{
    block_garments,
    garment::{
        GarmentTemplate, dxf_aama, export, grading, meshing::MeshingSettings, pdf_import,
        print_pdf, production_metrics, svg_import, tech_pack, valentina_import,
    },
    solver::{ReferenceSolver, SolverSettings},
};
use std::{
    fs::{self, File},
    io::{BufWriter, Write},
    path::PathBuf,
};

#[derive(Parser)]
#[command(
    about = "Validate, compile and assemble garment templates entirely on CPU",
    version
)]
struct Args {
    #[command(subcommand)]
    command: Command,
}
#[derive(Subcommand)]
enum Command {
    /// Write a small editable example. Refuses to overwrite an existing file.
    Example {
        output: PathBuf,
    },
    Validate {
        template: PathBuf,
    },
    /// Report net rest-mesh area and mass per panel and fabric (not nesting consumption).
    Metrics {
        template: PathBuf,
    },
    /// Write a graded block garment as a template: overcoat, peacoat, trench-coat,
    /// suit-jacket, suit, waistcoat, dress, skirt, shirt, pants, jumpsuit, bodysuit,
    /// cape or coat. Refuses to overwrite.
    BlockGarment {
        name: String,
        output: PathBuf,
        /// US4, US8, US12, US16 or US20.
        #[arg(long, default_value = "US4")]
        size: String,
    },
    /// Print the steps of the studio's workspace tour.
    Tour,
    /// Write a tech pack and bill of materials as an A4 PDF. Refuses to overwrite.
    TechPack {
        template: PathBuf,
        output: PathBuf,
        /// Write the headings in Spanish.
        #[arg(long)]
        spanish: bool,
    },
    /// Diagnose authored sewing without running simulation. Invalid sewing exits nonzero after JSON output.
    AuditSewing {
        template: PathBuf,
        /// Read the template embedded in a fitting-project v1 JSON; ignore avatar and draped state.
        #[arg(long)]
        project: bool,
    },
    /// Produce rest OBJ, preview and measured SVG outlines, and fiber frames.
    Bake {
        template: PathBuf,
        #[arg(long, default_value = "output/template-bake")]
        output: PathBuf,
    },
    /// Write the pieces as DXF-AAMA or DXF-ASTM (D6673), for pattern CAD, plotters and cutters.
    DxfExport {
        template: PathBuf,
        output: PathBuf,
        /// aama or astm.
        #[arg(long, default_value = "aama")]
        dialect: String,
        /// mm (metric) or in (english).
        #[arg(long, default_value = "mm")]
        units: String,
        /// The size the pieces are drawn in.
        #[arg(long, default_value = "")]
        size: String,
        /// Read the template embedded in a fitting-project v1 JSON.
        #[arg(long)]
        project: bool,
    },
    /// Read a DXF-AAMA or DXF-ASTM file: its dialect, units, pieces and what would not be
    /// imported, as JSON. A rule table (`.rul`) beside it is read too.
    DxfInspect {
        file: PathBuf,
    },
    /// Read a Valentina or Seamly2D draft (`.val`): its pieces, their sizes and what would
    /// not be imported, as JSON. With --output, also write the pieces as an unsewn template.
    ValImport {
        file: PathBuf,
        /// The individual measurements (`.vit`); the file the draft names when absent.
        #[arg(long)]
        measurements: Option<PathBuf>,
        /// Write a garment template with one panel per piece. Refuses to overwrite.
        #[arg(long)]
        output: Option<PathBuf>,
        /// Maximum curve-to-chord error, millimetres.
        #[arg(long, default_value_t = 0.1)]
        tolerance_mm: f64,
        /// Mesh spacing of the new panels, millimetres.
        #[arg(long, default_value_t = 25.)]
        mesh_mm: f64,
    },
    /// Read the closed vector paths of a PDF pattern: its pieces, their sizes and what would
    /// not be imported, as JSON. With --output, also write them as an unsewn template.
    PdfImport {
        file: PathBuf,
        /// Write a garment template with one panel per outline. Refuses to overwrite.
        #[arg(long)]
        output: Option<PathBuf>,
        /// Maximum curve-to-chord error, millimetres.
        #[arg(long, default_value_t = 0.1)]
        tolerance_mm: f64,
        /// Closed paths whose larger side is under this are left out, millimetres.
        #[arg(long, default_value_t = 20.)]
        min_size_mm: f64,
        /// Mesh spacing of the new panels, millimetres.
        #[arg(long, default_value_t = 25.)]
        mesh_mm: f64,
    },
    /// Write the garment in one size of its grading, as an ungraded template.
    GradeSize {
        template: PathBuf,
        output: PathBuf,
        /// The size's name.
        #[arg(long)]
        size: String,
        /// The size group's name; the first group when absent.
        #[arg(long)]
        group: Option<String>,
    },
    /// The points of measure in every size, as JSON (millimetres), or CSV with --csv.
    Pom {
        template: PathBuf,
        #[arg(long)]
        csv: bool,
    },
    /// Write the garment as a mesh for other 3D tools, in the format the output's extension
    /// names: .obj, .glb, .gltf, .fbx, .usda or .usdz. A template is written as it is laid
    /// out; a fitting project (--project) as it is draped. Prints what was written as JSON.
    ExportMesh {
        input: PathBuf,
        output: PathBuf,
        /// Read a fitting-project v1 JSON: its draped state, fabric images and avatar.
        #[arg(long)]
        project: bool,
        /// Remesh each piece as quads of this size (millimetres) along its grain. FBX, USD
        /// and OBJ keep the quads; glTF writes each as two triangles.
        #[arg(long)]
        quad_mm: Option<f64>,
        /// Write the project's avatar beside the garment.
        #[arg(long, requires = "project")]
        avatar: bool,
        /// Join each seam's two edges vertex to vertex (one connected mesh).
        #[arg(long, conflicts_with = "quad_mm")]
        weld: bool,
        /// Levels of detail after the full mesh (1 to 4), each with half the triangles of
        /// the one before; welded. For .glb, .gltf and .fbx.
        #[arg(long, conflicts_with = "quad_mm")]
        lods: Option<usize>,
        /// Skin the garment to the project's avatar rig, stored in its rest pose. For .glb,
        /// .gltf and .fbx.
        #[arg(long, requires = "project")]
        skin: bool,
    },
    /// Publish one Live Link frame of a template (as laid out) or a fitting project (as
    /// draped): the USD layer and its manifest in a folder and, with --port, to the receivers
    /// connected to that local port. See docs/live-link.md.
    LiveLink {
        input: PathBuf,
        folder: PathBuf,
        /// Read a fitting-project v1 JSON: its draped state and fabric images.
        #[arg(long)]
        project: bool,
        /// The layer's name without extension.
        #[arg(long, default_value = "garment")]
        name: String,
        /// Listen on this local port (0 takes a free one) and send the frame to receivers.
        #[arg(long)]
        port: Option<u16>,
        /// Publish once this many receivers have connected.
        #[arg(long, default_value_t = 0, requires = "port")]
        wait_receivers: usize,
        /// Stop waiting for receivers after this many seconds and publish anyway.
        #[arg(long, default_value_t = 30.)]
        timeout_s: f64,
    },
    /// Report a template's measurements, variables and formulas as JSON (millimetres). With
    /// --set NAME=MM, measurements are changed and the pattern re-evaluated first; --output
    /// writes the result as a template. The input is never changed.
    Formulas {
        template: PathBuf,
        /// A measurement to set, as NAME=MILLIMETRES. May be given several times.
        #[arg(long, value_name = "NAME=MM")]
        set: Vec<String>,
        /// Write the re-evaluated template here.
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// Weave fabric maps from threads (docs/weave-generator.md): base colour, normal,
    /// roughness, metallic, ambient occlusion and height PNGs in a folder, and what was
    /// written as JSON. The weave is a JSON spec (--spec) or a built-in example (--example:
    /// plain, twill, satin, basket, rib, herringbone, diamond_twill, tablet,
    /// supplementary_weft, variegated). Endless fabric unless --band-mm.
    /// With --project and --fabric the maps become that fabric's texture; with --project,
    /// --piece and --edge a band along that edge (needs --band-mm); --save writes the project.
    Weave {
        /// Folder for the PNG maps.
        output: PathBuf,
        #[arg(long, conflicts_with = "example")]
        spec: Option<PathBuf>,
        #[arg(long)]
        example: Option<String>,
        /// Weave a band this wide (mm) instead of an endless fabric.
        #[arg(long)]
        band_mm: Option<f64>,
        /// File name stem of the maps.
        #[arg(long, default_value = "weave")]
        name: String,
        /// A fitting-project v1 JSON to apply the weave to.
        #[arg(long, requires = "save")]
        project: Option<PathBuf>,
        #[arg(long, requires = "project", conflicts_with = "piece")]
        fabric: Option<String>,
        #[arg(long, requires_all = ["project", "edge", "band_mm"])]
        piece: Option<String>,
        #[arg(long, requires = "piece")]
        edge: Option<String>,
        /// Where to write the changed project; refuses to overwrite an existing file.
        #[arg(long, requires = "project")]
        save: Option<PathBuf>,
    },
    Simulate {
        template: PathBuf,
        #[arg(long, default_value = "output/template-simulation")]
        output: PathBuf,
        #[arg(long, default_value_t = 30)]
        steps: usize,
        #[arg(long,default_value_t=1.0/60.0)]
        dt: f64,
        #[arg(long, default_value_t = 2)]
        threads: usize,
    },
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    match Args::parse().command {
        Command::Weave {
            output,
            spec,
            example,
            band_mm,
            name,
            project,
            fabric,
            piece,
            edge,
            save,
        } => {
            use fashioncraft::garment::woven;
            let spec: woven::WeaveSpec = match (spec, example) {
                (Some(path), _) => serde_json::from_str(&fs::read_to_string(path)?)?,
                (None, Some(kind)) => woven::example(&kind).ok_or_else(|| {
                    format!("Unknown example {kind}: use {}", woven::EXAMPLES.join(", "))
                })?,
                (None, None) => return Err("Give --spec or --example".into()),
            };
            let mode = match band_mm {
                Some(width_mm) => woven::WeaveMode::Band { width_mm },
                None => woven::WeaveMode::Endless,
            };
            let maps = woven::generate(&spec, mode)?;
            let output = std::path::absolute(&output)?;
            let written = woven::write_maps(&maps, &output, &woven::file_stem(&name))?;
            if let (Some(project_path), Some(save)) = (project, save) {
                if save.exists() {
                    return Err(format!("{} exists; not overwritten", save.display()).into());
                }
                let mut project = fashioncraft::fitting::FittingProject::load(&project_path)?;
                let assets = woven::MapAssets::register(&written, |path| {
                    let id = (1..)
                        .map(|k| format!("woven_{k}"))
                        .find(|id| !project.image_assets.iter().any(|a| &a.id == id))
                        .unwrap();
                    project
                        .image_assets
                        .push(fashioncraft::fitting::ImageAsset {
                            id: id.clone(),
                            path,
                        });
                    id
                });
                let command = if let Some(fabric) = fabric {
                    let appearance = woven::fabric_appearance(
                        project.template.fabric_appearance.get(&fabric),
                        &spec,
                        &maps,
                        &assets,
                    );
                    fashioncraft::authoring::Command::WovenFabric {
                        fabric,
                        appearance,
                        spec: spec.clone(),
                    }
                } else if let (Some(piece), Some(edge)) = (piece, edge) {
                    let id = format!("band_{}", woven::file_stem(&format!("{piece}_{edge}")));
                    fashioncraft::authoring::Command::WovenBand {
                        band: woven::WovenBand::new(id, piece, edge, spec.clone(), &maps, assets),
                    }
                } else {
                    return Err("With --project, give --fabric, or --piece and --edge".into());
                };
                let edit = fashioncraft::authoring::apply(&project.template, command)?;
                project.template = edit.template;
                project.save(&save)?;
            }
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "size_px": maps.size(),
                    "threads": maps.threads,
                    "px_per_thread": maps.px_per_thread,
                    "mm_per_px": maps.mm_per_px,
                    "repeat_mm": maps.repeat_mm,
                    "files": written,
                }))?
            );
        }
        Command::Example { output } => {
            let t = GarmentTemplate::two_panel_demo();
            t.compile()?;
            let mut file = File::create_new(output)?;
            file.write_all(serde_json::to_string_pretty(&t)?.as_bytes())?;
        }
        Command::Validate { template } => {
            let t = GarmentTemplate::load(&template)?;
            let g = t.compile()?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                "name":t.name,"panels":g.panels.len(),"vertices":g.mesh.uv.len(),"triangles":g.mesh.triangles.len(),
                "seams":g.seams.len(),"initial_gap_m":g.max_seam_gap(&g.initial_state.x),"warnings":g.warnings}))?
            );
        }
        Command::Metrics { template } => {
            let template = GarmentTemplate::load(&template)?;
            let report = production_metrics::report(&template)?;
            println!("{}", serde_json::to_string_pretty(&report)?);
        }
        Command::BlockGarment { name, output, size } => {
            let garment = block_garments::BlockGarment::from_id(&name)
                .ok_or_else(|| format!("Unknown block garment {name}"))?;
            let size = block_garments::sizes()
                .into_iter()
                .find(|s| s.name.eq_ignore_ascii_case(&size))
                .ok_or_else(|| format!("Unknown size {size}"))?;
            let template = block_garments::build(garment, &size)?;
            let mut file = File::create_new(&output)?;
            file.write_all(serde_json::to_string_pretty(&template)?.as_bytes())?;
        }
        Command::Tour => {
            for (i, step) in tour_steps::STEPS.iter().enumerate() {
                println!("{}. {}\n   {}", i + 1, step.title, step.body);
            }
        }
        Command::TechPack {
            template,
            output,
            spanish,
        } => {
            let template = GarmentTemplate::load(&template)?;
            let language = if spanish {
                print_pdf::PrintLanguage::Spanish
            } else {
                print_pdf::PrintLanguage::English
            };
            let (bytes, summary) = tech_pack::tech_pack_pdf(&template, language)?;
            File::create_new(&output)?.write_all(&bytes)?;
            println!(
                "{}",
                serde_json::json!({
                    "pages": summary.pages, "pieces": summary.pieces,
                    "fabrics": summary.fabrics, "seams": summary.seams, "trims": summary.trims
                })
            );
        }
        Command::AuditSewing { template, project } => {
            // The regular loader compiles first and would hide all but the first
            // sewing error. Geometry validation remains inside the audit.
            let json = fs::read_to_string(template)?;
            let template: GarmentTemplate = if project {
                let project: fashioncraft::fitting::FittingProject = serde_json::from_str(&json)?;
                if project.version != 1 {
                    return Err("Unsupported fitting project version".into());
                }
                project.template
            } else {
                serde_json::from_str(&json)?
            };
            let report = fashioncraft::garment::seam::audit::report(&template)?;
            println!("{}", serde_json::to_string_pretty(&report)?);
            if !report.valid {
                return Err("Invalid authored sewing; inspect the JSON diagnostics".into());
            }
        }
        Command::Bake { template, output } => {
            let t = GarmentTemplate::load(&template)?;
            let g = t.compile()?;
            export::write_artifacts(&t, &g, &g.initial_state, &output)?;
            println!("CPU artifacts written to {}", output.display());
        }
        Command::DxfExport {
            template,
            output,
            dialect,
            units,
            size,
            project,
        } => {
            let t = if project {
                let p: fashioncraft::fitting::FittingProject =
                    serde_json::from_str(&fs::read_to_string(&template)?)?;
                p.template
            } else {
                GarmentTemplate::load(&template)?
            };
            let dialect = match dialect.to_lowercase().as_str() {
                "aama" => dxf_aama::Dialect::Aama,
                "astm" => dxf_aama::Dialect::Astm,
                other => return Err(format!("Unknown dialect {other}: use aama or astm").into()),
            };
            let units = match units.to_lowercase().as_str() {
                "mm" | "metric" => dxf_aama::Units::Millimetres,
                "in" | "inch" | "inches" | "english" => dxf_aama::Units::Inches,
                other => return Err(format!("Unknown units {other}: use mm or in").into()),
            };
            // A graded garment goes out in its base size, with its rule table beside it.
            let grading::dxf::Export { pieces, table } = grading::dxf::export(
                &t,
                &dxf_aama::template::PieceOptions {
                    size: size.clone(),
                    ..Default::default()
                },
                units,
                dialect,
            )?;
            let mut table = table;
            let rul_path = output.with_extension("rul");
            if let Some(table) = &mut table {
                table.name = grading::rul::size_word(
                    &output
                        .file_stem()
                        .map(|s| s.to_string_lossy().to_uppercase())
                        .unwrap_or_default(),
                );
            }
            let bytes = dxf_aama::write(
                &pieces,
                &dxf_aama::WriteOptions {
                    dialect,
                    units,
                    style: t.name.clone(),
                    sample_size: table.as_ref().map_or(size, |t| t.sample.clone()),
                    author: dxf_aama::template::author(),
                    created: Some(dxf_aama::template::now_utc()),
                    grade_rule_table: table.as_ref().map(|t| t.name.clone()).unwrap_or_default(),
                },
            )?;
            fs::write(&output, bytes)?;
            println!(
                "{} pieces written to {} as {}",
                pieces.len(),
                output.display(),
                dialect.label()
            );
            if let Some(table) = &table {
                fs::write(&rul_path, grading::rul::write(table)?)?;
                println!(
                    "{} grade rules for sizes {} (sample {}) written to {}",
                    table.rules.len(),
                    table.sizes.join(" "),
                    table.sample,
                    rul_path.display()
                );
            }
        }
        Command::ValImport {
            file,
            measurements,
            output,
            tolerance_mm,
            mesh_mm,
        } => {
            let text = valentina_import::load(&file)?;
            let (measurements_file, measurements_note) = match measurements {
                Some(path) => (Some(path), None),
                None => match valentina_import::locate_measurements(&file, &text) {
                    Ok(found) => (found, None),
                    Err(e) => (None, Some(e)),
                },
            };
            let measurements = match &measurements_file {
                Some(path) => Some(valentina_import::read_vit(&valentina_import::load(path)?)?),
                None => None,
            };
            let drawing = valentina_import::read_val(
                &text,
                measurements.as_ref(),
                valentina_import::Options {
                    chord_error_m: tolerance_mm * 0.001,
                },
            )?;
            let pieces = outline_summary(&drawing);
            if let Some(output) = &output {
                write_outline_template(&file, &drawing, mesh_mm, valentina_import::KIND, output)?;
            }
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "measurements": measurements_file.map(|p| p.display().to_string()),
                    "measurements_note": measurements_note,
                    "pieces": pieces,
                    "losses": drawing.losses,
                    "template": output.map(|p| p.display().to_string()),
                }))?
            );
        }
        Command::PdfImport {
            file,
            output,
            tolerance_mm,
            min_size_mm,
            mesh_mm,
        } => {
            let bytes = std::fs::read(&file)?;
            let drawing = pdf_import::read_pdf(
                &bytes,
                pdf_import::Options {
                    chord_error_m: tolerance_mm * 0.001,
                    min_size_m: min_size_mm * 0.001,
                },
            )?;
            if let Some(output) = &output {
                write_outline_template(&file, &drawing, mesh_mm, pdf_import::KIND, output)?;
            }
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "pieces": outline_summary(&drawing),
                    "losses": drawing.losses,
                    "template": output.map(|p| p.display().to_string()),
                }))?
            );
        }
        Command::DxfInspect { file } => {
            let text = dxf_aama::load(&file)?;
            let pattern = dxf_aama::read(&text, Default::default())?;
            let pieces: Vec<_> = pattern
                .pieces
                .iter()
                .map(|p| {
                    let converted = dxf_aama::template::convert(p);
                    serde_json::json!({
                        "name": p.name,
                        "size": p.size,
                        "quantity": format!("{},{}", p.quantity.right, p.quantity.left),
                        "material": p.material,
                        "sew_line": p.sew.is_some(),
                        "notches": p.notches.len(),
                        "cutouts": p.cutouts.len(),
                        "internal_lines": p.internal.len(),
                        "grain_degrees": converted.as_ref().ok().map(|c| c.grain_degrees),
                        "boundaries": converted.as_ref().ok().map(|c| c.polygon.points.len()),
                        "size_mm": converted.as_ref().ok().map(|c| [c.size.x * 1000., c.size.y * 1000.]),
                        "notes": converted.as_ref().map(|c| c.notes.clone()).unwrap_or_else(|e| vec![e.clone()]),
                        "grade_points": p.grade_points.len(),
                    })
                })
                .collect();
            let issues: Vec<_> = pattern
                .issues
                .iter()
                .map(|i| {
                    serde_json::json!({"piece": i.piece, "layer": i.layer, "entity": i.entity,
                        "reason": i.reason, "count": i.count})
                })
                .collect();
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "dialect": pattern.dialect.label(),
                    "dialect_reason": pattern.dialect_reason,
                    "version": pattern.version,
                    "units": pattern.units.map(|u| u.label()),
                    "units_source": pattern.units_source,
                    "style": pattern.style,
                    "sample_size": pattern.sample_size,
                    "author": pattern.author,
                    "pieces": pieces,
                    "not_imported": issues,
                    "rule_table": grading::rul::beside(&file).map(|path| {
                        match fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| grading::rul::read(&t)) {
                            Ok(t) => serde_json::json!({"file": path.display().to_string(),
                                "name": t.name, "sizes": t.sizes, "sample": t.sample,
                                "rules": t.rules.len(), "notes": t.notes}),
                            Err(e) => serde_json::json!({"file": path.display().to_string(), "error": e}),
                        }
                    }),
                }))?
            );
        }
        Command::GradeSize {
            template,
            output,
            size,
            group,
        } => {
            let t = GarmentTemplate::load(&template)?;
            let g = t.grading.as_ref().ok_or("The garment is not graded")?;
            let group = match &group {
                Some(name) => g
                    .groups
                    .iter()
                    .find(|x| x.name.eq_ignore_ascii_case(name) || &x.id == name)
                    .ok_or_else(|| format!("No size group {name}"))?,
                None => &g.groups[0],
            };
            let id = group
                .sizes
                .iter()
                .find(|s| s.name.eq_ignore_ascii_case(&size) || s.id == size)
                .ok_or_else(|| format!("No size {size} in {}", group.name))?
                .id
                .clone();
            let sized = grading::apply::template_in_size(&t, &group.id, &id)?;
            sized.compile()?;
            fs::write(&output, serde_json::to_string_pretty(&sized)?)?;
            println!("{} in size {size} written to {}", t.name, output.display());
        }
        Command::Pom { template, csv } => {
            let t = GarmentTemplate::load(&template)?;
            if csv {
                print!("{}", grading::pom::csv(&t));
                return Ok(());
            }
            let g = t.grading.as_ref().ok_or("The garment is not graded")?;
            let rows: Vec<_> = grading::pom::table(&t)
                .into_iter()
                .map(|row| {
                    let group = g.group(&row.group).expect("listed");
                    let values: serde_json::Map<String, serde_json::Value> = row
                        .values
                        .iter()
                        .map(|(s, v)| {
                            let value = match v {
                                Ok(v) => serde_json::json!((v * 1e4).round() / 10.),
                                Err(e) => serde_json::json!(e),
                            };
                            (group.name_of(s).to_string(), value)
                        })
                        .collect();
                    serde_json::json!({"name": row.name, "group": group.name,
                        "base": group.base_name(), "tolerance_mm": row.tolerance_m * 1000.,
                        "values_mm": values})
                })
                .collect();
            println!("{}", serde_json::to_string_pretty(&rows)?);
        }
        Command::ExportMesh {
            input,
            output,
            project,
            quad_mm,
            avatar,
            weld,
            lods,
            skin,
        } => {
            use fashioncraft::export_mesh::{self, MeshOptions, skin::Skeleton};
            let mut skeleton = None;
            let (template, garment, state, images, body) = if project {
                let project = fashioncraft::fitting::FittingProject::load(&input)?;
                if skin {
                    skeleton = Some(Skeleton::of_project(&project)?);
                }
                let scene = project.compile()?;
                let images: Vec<(String, PathBuf)> = project
                    .image_assets
                    .iter()
                    .map(|a| (a.id.clone(), a.path.clone()))
                    .collect();
                let body = if avatar {
                    project.body_surface()?
                } else {
                    None
                };
                (
                    project.template.clone(),
                    scene.garment.as_ref().clone(),
                    scene.state,
                    images,
                    body,
                )
            } else {
                let template = GarmentTemplate::load(&input)?;
                let garment = template.compile()?;
                let state = garment.initial_state.clone();
                (template, garment, state, vec![], None)
            };
            let options = MeshOptions {
                retopology: quad_mm.map(|mm| mm / 1000.),
                weld,
                lods: (1..=lods.unwrap_or(0))
                    .map(|k| 0.5f64.powi(k as i32))
                    .collect(),
                skin: skeleton.as_ref(),
            };
            let scene = export_mesh::Scene {
                template: &template,
                garment: &garment,
                state: &state,
                images: &images,
                avatar: body.as_ref(),
                take: None,
            };
            let quality = export_mesh::write(&scene, &options, &output)?;
            let levels = export_mesh::level_triangles(&scene, &options)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "output": output,
                    "quad_mm": quad_mm,
                    "mesh": quality,
                    "welded": options.welded(),
                    "level_triangles": levels,
                    "skinned_bones": skeleton.as_ref().map(|s| s.rig.bones.len()),
                }))?
            );
        }
        Command::LiveLink {
            input,
            folder,
            project,
            name,
            port,
            wait_receivers,
            timeout_s,
        } => {
            use fashioncraft::live_link::{self, LinkConfig, LiveLink, Reason};
            use std::io::Write;
            let (template, garment, state, images) = if project {
                let project = fashioncraft::fitting::FittingProject::load(&input)?;
                let scene = project.compile()?;
                let images: Vec<(String, PathBuf)> = project
                    .image_assets
                    .iter()
                    .map(|a| (a.id.clone(), a.path.clone()))
                    .collect();
                (
                    project.template.clone(),
                    scene.garment.as_ref().clone(),
                    scene.state,
                    images,
                )
            } else {
                let template = GarmentTemplate::load(&input)?;
                let garment = template.compile()?;
                let state = garment.initial_state.clone();
                (template, garment, state, vec![])
            };
            let mut link = LiveLink::start(LinkConfig {
                folder: std::path::absolute(&folder)?,
                name,
                port,
            })?;
            // One line at once, so a script learns the port before any receiver connects.
            println!("{}", serde_json::to_string(&link.status())?);
            std::io::stdout().flush()?;
            let deadline = std::time::Instant::now()
                + std::time::Duration::try_from_secs_f64(timeout_s).unwrap_or_default();
            while link.status().receivers < wait_receivers && std::time::Instant::now() < deadline {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            let frame = live_link::frame(
                &fashioncraft::usd_export::UsdScene {
                    template: &template,
                    garment: &garment,
                    state: &state,
                    images: &images,
                    avatar: None,
                    take: None,
                },
                Reason::Start,
            )?;
            let manifest = link.publish(&frame)?;
            let status = link.status();
            // Turning the link off sends the frame to the receivers, then closes the port.
            drop(link);
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "manifest": manifest,
                    "layer": status.layer,
                    "receivers": status.receivers,
                }))?
            );
        }
        Command::Formulas {
            template,
            set,
            output,
        } => {
            let mut template = GarmentTemplate::load(&template)?;
            for assignment in &set {
                let (name, value) = assignment
                    .split_once('=')
                    .ok_or_else(|| format!("--set takes NAME=MM, not '{assignment}'"))?;
                let value_mm: f64 = value
                    .trim()
                    .parse()
                    .map_err(|_| format!("'{value}' is not a number of millimetres"))?;
                template = fashioncraft::authoring::apply(
                    &template,
                    fashioncraft::authoring::Command::SetMeasurement {
                        name: name.trim().to_string(),
                        value_mm: Some(value_mm),
                    },
                )?
                .template;
            }
            let formulas = template.formulas.clone().unwrap_or_default();
            let residuals = fashioncraft::authoring::formula_residuals(&template);
            let variables: serde_json::Map<String, serde_json::Value> = formulas
                .variables
                .iter()
                .map(|(name, source)| {
                    let value = match formulas.value(name) {
                        Ok(mm) => serde_json::json!({"formula": source, "value_mm": mm}),
                        Err(e) => serde_json::json!({"formula": source, "error": e}),
                    };
                    (name.clone(), value)
                })
                .collect();
            let rules: Vec<serde_json::Value> = formulas
                .rules
                .iter()
                .zip(&residuals)
                .map(|(rule, off)| {
                    let mut row = serde_json::json!({
                        "panel": rule.panel,
                        "target": rule.target,
                        "sets": rule.target.describe(),
                        "formula": rule.formula,
                    });
                    match (&formulas.evaluate(&rule.formula), off) {
                        (Ok(mm), Ok(off)) => {
                            row["value_mm"] = (*mm).into();
                            row["off_mm"] = (off * 1000.).into();
                        }
                        (Err(e), _) | (_, Err(e)) => row["error"] = e.clone().into(),
                    }
                    row
                })
                .collect();
            if let Some(output) = &output {
                template.save(output)?;
            }
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "measurements": formulas.measurements,
                    "variables": variables,
                    "rules": rules,
                    "output": output,
                }))?
            );
        }
        Command::Simulate {
            template,
            output,
            steps,
            dt,
            threads,
        } => {
            if steps == 0 || !(1..=64).contains(&threads) {
                return Err("Require steps > 0 and 1..64 CPU threads".into());
            }
            rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build_global()?;
            let settings = SolverSettings {
                dt,
                ..Default::default()
            };
            settings.validate()?;
            let t = GarmentTemplate::load(&template)?;
            let g = t.compile()?;
            let mut state = g.initial_state.clone();
            let initial_gap = g.max_seam_gap(&state.x);
            fs::create_dir_all(&output)?;
            fs::write(output.join("initial.obj"), export::obj(&g, &state))?;
            let mut log = BufWriter::new(File::create(output.join("metrics.jsonl"))?);
            let mut converged = 0;
            let mut last = None;
            for _ in 0..steps {
                let metrics = ReferenceSolver::step_garment(&g, &mut state, &settings, None)?;
                converged += usize::from(metrics.converged);
                serde_json::to_writer(&mut log, &metrics)?;
                writeln!(log)?;
                last = Some(metrics);
            }
            log.flush()?;
            export::write_artifacts(&t, &g, &state, &output)?;
            let report = serde_json::json!({"backend":"cpu-f64","gpu_initialized":false,"threads":threads,"solver":settings,
                "steps":steps,"converged_steps":converged,"initial_seam_gap_m":initial_gap,"final_seam_gap_m":g.max_seam_gap(&state.x),
                "last_step":last,"warnings":g.warnings});
            fs::write(
                output.join("run.json"),
                serde_json::to_string_pretty(&report)?,
            )?;
            println!("{}", serde_json::to_string_pretty(&report)?);
            if converged != steps {
                return Err(
                    "Some steps did not converge; inspect metrics.jsonl before using the result"
                        .into(),
                );
            }
        }
    }
    Ok(())
}

/// Each outline's name, point count and size, for the import subcommands' JSON.
fn outline_summary(drawing: &svg_import::Drawing) -> Vec<serde_json::Value> {
    drawing
        .outlines
        .iter()
        .map(|o| {
            let (lo, hi) = o.points.iter().fold(
                (glam::DVec2::INFINITY, glam::DVec2::NEG_INFINITY),
                |(lo, hi), p| (lo.min(*p), hi.max(*p)),
            );
            serde_json::json!({
                "name": o.name,
                "points": o.points.len(),
                "size_mm": [(hi.x - lo.x) * 1000., (hi.y - lo.y) * 1000.],
            })
        })
        .collect()
}

/// Every outline as an unsewn panel of an otherwise empty garment that keeps the demo's
/// fabric, written to `output` (never over an existing file).
fn write_outline_template(
    source: &std::path::Path,
    drawing: &svg_import::Drawing,
    mesh_mm: f64,
    kind: svg_import::OutlineKind,
    output: &std::path::Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut base = GarmentTemplate::two_panel_demo();
    base.panels.clear();
    base.seams.clear();
    base.name = source
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Imported pattern".into());
    let fabric = base.fabrics[0].id.clone();
    let edit = svg_import::prepare_outlines(
        &base,
        drawing,
        &(0..drawing.outlines.len()).collect::<Vec<_>>(),
        &fabric,
        MeshingSettings {
            target_edge_m: mesh_mm * 0.001,
            ..Default::default()
        },
        glam::DVec3::new(0., 1.5, 0.5),
        kind,
    )?;
    let mut out = File::create_new(output)?;
    out.write_all(serde_json::to_string_pretty(&edit.template)?.as_bytes())?;
    Ok(())
}
