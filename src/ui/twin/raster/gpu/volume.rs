//! World-space occlusion for the assembled case. One small, immutable density
//! texture per mesh. No animation history, per-frame shadow pass or readback.
use super::*;

const WIDTH: usize = 80;
const HEIGHT: usize = 128;
const DEPTH: usize = 64;
const LEVELS: usize = 4;

// Four millimetres per cell. Leave an empty border so clamp sampling beyond
// the case does not repeat the outer panels. Sample across the shortest edge
// last to bound work even for the numerous long, thin fins and case rails.
fn stamp(cells: &mut [u8], [a, b, c]: [V; 3]) {
    let length = |v: V| v.0.abs().max(v.1.abs()).max(v.2.abs());
    let (mut u, mut v, mut w) = (a, b, c);
    if length(c - a) < length(b - a) {
        std::mem::swap(&mut v, &mut w);
    }
    if length(c - b) < length(v - u) {
        (u, v, w) = (b, c, a);
    }
    let rows = (length(w - u).max(length(w - v)) * 0.5).ceil().max(1.);
    let cols = (length(v - u) * 0.5).ceil();
    for row in 0..=rows as usize {
        let t = row as f32 / rows;
        let p = u + (w - u) * t;
        let count = (cols * (1. - t)).ceil();
        let step = (v - u) * ((1. - t) / count.max(1.));
        for col in 0..=count as usize {
            let V(x, y, z) = p + step * col as f32;
            let x = (x * 0.25 + WIDTH as f32 * 0.5) as usize;
            let y = (y * 0.25 + HEIGHT as f32 * 0.5) as usize;
            let z = (z * 0.25 + DEPTH as f32 * 0.5) as usize;
            if x < WIDTH && y < HEIGHT && z < DEPTH {
                cells[(z * HEIGHT + y) * WIDTH + x] = 255;
            }
        }
    }
}

fn density(mesh: &Mesh) -> [Vec<u8>; LEVELS] {
    let mut levels = std::array::from_fn(|level| vec![0; (WIDTH * HEIGHT * DEPTH) >> (level * 3)]);
    for face in &mesh.faces {
        // Moving blades receive light but must never cast a frozen silhouette.
        // Their contact shadows come from the live camera depth buffer.
        if face.rotor.is_none() && face.color >> 24 == 0 {
            stamp(&mut levels[0], face.vertices);
        }
    }
    for i in 1..LEVELS {
        let (prev, out) = levels.split_at_mut(i);
        let (w, h) = (WIDTH >> i, HEIGHT >> i);
        for (z, pair) in prev[i - 1].chunks_exact(8 * w * h).enumerate() {
            let (a, b) = pair.split_at(4 * w * h);
            for (y, (u, v)) in a.chunks_exact(4 * w).zip(b.chunks_exact(4 * w)).enumerate() {
                let (u0, u1) = u.split_at(2 * w);
                let (v0, v1) = v.split_at(2 * w);
                let row = &mut out[0][(z * h + y) * w..][..w];
                for (x, d) in row.iter_mut().enumerate() {
                    let sum = |r: &[u8]| u16::from(r[x * 2]) + u16::from(r[x * 2 + 1]);
                    *d = ((sum(u0) + sum(u1) + sum(v0) + sum(v1) + 4) / 8) as u8;
                }
            }
        }
    }
    levels
}

pub(super) fn upload(device: &ID3D11Device, mesh: &Mesh) -> Result<ID3D11ShaderResourceView> {
    let desc = D3D11_TEXTURE3D_DESC {
        Width: WIDTH as u32,
        Height: HEIGHT as u32,
        Depth: DEPTH as u32,
        MipLevels: LEVELS as u32,
        Format: DXGI_FORMAT_R8_UNORM,
        Usage: D3D11_USAGE_IMMUTABLE,
        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
        ..Default::default()
    };
    let layers = density(mesh);
    let initial: [_; LEVELS] = std::array::from_fn(|i| D3D11_SUBRESOURCE_DATA {
        pSysMem: layers[i].as_ptr().cast(),
        SysMemPitch: (WIDTH >> i) as u32,
        SysMemSlicePitch: ((WIDTH * HEIGHT) >> (2 * i)) as u32,
    });
    // Each level owns width*height*depth bytes until CreateTexture3D returns.
    unsafe {
        let texture = create(|o| device.CreateTexture3D(&desc, Some(initial.as_ptr()), Some(o)))?;
        create(|o| device.CreateShaderResourceView(&texture, None, Some(o)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_static_solids_cast_and_mips_keep_coverage() {
        let mut mesh = ch270::chassis::case_with(Default::default());
        let full = density(&mesh);
        assert!(full.iter().map(Vec::len).sum::<usize>() < 768 * 1024);
        let fraction = |level: &Vec<u8>| {
            level.iter().map(|&x| f64::from(x)).sum::<f64>() / (255. * level.len() as f64)
        };
        for level in &full {
            assert!((0.01..0.65).contains(&fraction(level)));
            assert!((fraction(level) - fraction(&full[0])).abs() < 0.003);
        }
        mesh.faces
            .retain(|f| f.rotor.is_some() || f.color >> 24 != 0);
        assert!(density(&mesh).iter().flatten().all(|&b| b == 0));
    }
}
