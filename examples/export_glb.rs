//! Export the same millimetre mesh used by the Windows UI as an editable
//! glTF 2.0 scene. No sensor samples, personal paths or photos are embedded.
use ch270::chassis::{self, Face, Finish, Part, V};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    env,
    fs::File,
    io::{self, Write},
};

fn material(finish: Finish) -> Value {
    let color = finish.base;
    let linear = |shift: u32| {
        let channel = ((color >> shift) & 255) as f32 / 255.;
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    };
    let (r, g, b) = (linear(16), linear(8), linear(0));
    let hi = color >> 24;
    let alpha = if hi == 0 { 1. } else { hi as f32 / 255. };
    let mut m = json!({
        "doubleSided":true,
        "pbrMetallicRoughness":{"baseColorFactor":[r,g,b,alpha],"metallicFactor":finish.metal as f32 / 255., "roughnessFactor":finish.roughness()}
    });
    if alpha < 1. {
        m["alphaMode"] = json!("BLEND");
    }
    if hi == 255 {
        m["emissiveFactor"] = json!([r, g, b]);
    }
    m
}

fn bounds<'a>(faces: impl Iterator<Item = &'a Face>) -> (V, V) {
    let mut low = V(f32::MAX, f32::MAX, f32::MAX);
    let mut high = low * (-1.);
    for v in faces.flat_map(|face| face.vertices) {
        low = V(low.0.min(v.0), low.1.min(v.1), low.2.min(v.2));
        high = V(high.0.max(v.0), high.1.max(v.1), high.2.max(v.2));
    }
    (low, high)
}

fn scene() -> (Value, Vec<u8>) {
    let geometry = chassis::case_detailed(Default::default(), chassis::Detail::Full);
    let mut groups: BTreeMap<Part, BTreeMap<Finish, Vec<&Face>>> = BTreeMap::new();
    for f in &geometry.faces {
        groups
            .entry(f.part)
            .or_default()
            .entry(f.finish())
            .or_default()
            .push(f);
    }
    let (mut bin, mut nodes, mut views, mut accessors, mut meshes, mut materials) =
        (vec![], vec![], vec![], vec![], vec![], vec![]);
    let mut palette = BTreeMap::new();
    let meters = |p: V| [p.0 * 0.001, p.1 * 0.001, p.2 * 0.001];
    for (part, colors) in groups {
        let (min, max) = bounds(colors.values().flatten().copied());
        let center = (min + max) * 0.5;
        let mut primitives = vec![];
        for (finish, faces) in colors {
            let start = bin.len();
            for f in &faces {
                for (p, V(nx, ny, nz)) in f.vertices.into_iter().zip(geometry.normals(f)) {
                    for val in meters(p - center).into_iter().chain([nx, ny, nz]) {
                        bin.extend_from_slice(&val.to_le_bytes());
                    }
                }
            }
            let (lo, hi) = bounds(faces.iter().copied());
            let index = views.len();
            views.push(json!({"buffer":0,"byteOffset":start,"byteLength":bin.len()-start,"byteStride":24,"target":34962}));
            let pos = accessors.len();
            let count = faces.len() * 3;
            accessors.push(json!({"bufferView":index,"componentType":5126,"count":count,"type":"VEC3","min":meters(lo-center),"max":meters(hi-center)}));
            accessors.push(json!({"bufferView":index,"byteOffset":12,"componentType":5126,"count":count,"type":"VEC3"}));
            let mat = *palette.entry(finish).or_insert_with(|| {
                materials.push(material(finish));
                materials.len() - 1
            });
            primitives.push(json!({"attributes":{"POSITION":pos,"NORMAL":pos+1},"material":mat}));
        }
        nodes.push(json!({"name":part.label(),"mesh":meshes.len(),"translation":meters(center)}));
        meshes.push(json!({"name":part.label(),"primitives":primitives}));
    }
    let doc = json!({
        "asset":{"version":"2.0","generator":concat!("CH270 Rust ",env!("CARGO_PKG_VERSION"))},
        "scene":0,"scenes":[{"name":"CH270 DIGITAL","nodes":(0..nodes.len()).collect::<Vec<_>>()}],
        "nodes":nodes,"meshes":meshes,"materials":materials,"accessors":accessors,
        "bufferViews":views,"buffers":[{"byteLength":bin.len()}]
    });
    (doc, bin)
}

fn main() -> io::Result<()> {
    let path = env::args_os()
        .nth(1)
        .unwrap_or_else(|| "CH270-DIGITAL.glb".into());
    let (doc, bin) = scene();
    let mut json = serde_json::to_vec(&doc)?;
    json.resize(json.len().next_multiple_of(4), b' ');
    let mut out = File::create_new(path)?;
    out.write_all(b"glTF")?;
    out.write_all(&2u32.to_le_bytes())?;
    out.write_all(&((28 + json.len() + bin.len()) as u32).to_le_bytes())?;
    for (tag, data) in [(b"JSON", json), (b"BIN\0", bin)] {
        out.write_all(&(data.len() as u32).to_le_bytes())?;
        out.write_all(tag)?;
        out.write_all(&data)?;
    }
    println!("Exported {} parts", doc["nodes"].as_array().unwrap().len());
    Ok(())
}
