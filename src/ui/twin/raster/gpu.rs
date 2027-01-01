//! Hardware Direct3D 11 scene. The native window composites GDI labels over a
//! cached DIB. Blade angles and temperature colors update the constant buffer.
use super::{
    super::RenderKey,
    region::{Rect, Sweep},
};
use super::{
    Camera, DIST, HEIGHT, Image, Mesh, Part, Projection, V, WIDTH, annotate, live, prepare,
};
use ch270::chassis::{ROOF_PANEL, ROOF_WIRE, ROTORS, Rotor, SIDE_PANEL, SIDE_WIRE, ZONES};
use ch270::model::Quality;
use windows::{
    Win32::{
        Foundation::{E_FAIL, HMODULE, RECT},
        Graphics::{Direct3D::*, Direct3D11::*, Dxgi::Common::*},
    },
    core::{Error, Result, s},
};

pub(super) const PARTS: [Part; 16] = [
    Part::Empty,
    Part::Case,
    Part::Board,
    Part::Memory,
    Part::Cpu,
    Part::Gpu,
    Part::Psu,
    Part::Fan,
    Part::Top,
    Part::Side,
    Part::Bottom,
    Part::Display,
    Part::Storage,
    Part::GpuPcb,
    Part::CpuPackage,
    Part::CpuLid,
];

const DISPLAY_BIT: u16 = 1 << (Part::Display as u8);

fn part(word: u32) -> Part {
    PARTS[((word >> 24) & 15) as usize]
}

// A partial readback normally covers only blades, leaving the existing
// digits and hover outline intact. If it overlaps the strip, restore base
// colours from the clean texture and let update() reapply the overlay.
fn restore_display(image: &mut Image, dirty: Rect, pixel: impl Fn(usize, usize) -> u32) {
    if dirty.y1 <= image.display_rows.start || dirty.y0 >= image.display_rows.end {
        return;
    }
    image.display_overlay = None;
    let width = image.width;
    let restore = |i: usize, base: &mut u32| {
        let (x, y) = (i % width, i / width);
        if (dirty.x0..dirty.x1).contains(&x) && (dirty.y0..dirty.y1).contains(&y) {
            *base = pixel(x, y) & 0xffffff;
        }
    };
    for s in &mut image.spots {
        restore(s.pixel, &mut s.base);
    }
    for (i, c) in &mut image.base_edge {
        restore(*i, c);
    }
}

// Every resolved pixel carries its pick ID and an optional front-plane
// flag. Long runs of background or one component need one lookup per
// eight pixels. Use the scalar path at silhouettes and for odd widths.
fn unpack<const CHANNELS: usize>(
    src: &[u32],
    pixels: &mut [u32],
    ids: &mut [Part],
    depth: &mut [f32],
    track: bool,
) -> (u16, bool) {
    debug_assert_eq!(src.len(), pixels.len() * CHANNELS);
    debug_assert_eq!(pixels.len(), ids.len());
    debug_assert_eq!(depth.len(), pixels.len() * (CHANNELS - 1));
    let mut visible = 0;
    let mut changed = false;
    let (words, tail) = src.as_chunks::<CHANNELS>().0.as_chunks::<8>();
    let (colors, rest) = pixels.as_chunks_mut::<8>();
    let (tags, last) = ids.as_chunks_mut::<8>();
    let (depths, end) = depth.as_chunks_mut::<8>();
    for (i, ((samples, rgb), dst)) in words.iter().zip(colors).zip(tags).enumerate() {
        if CHANNELS == 2 {
            depths[i] = samples.map(|v| f32::from_bits(v[1]));
        }
        let block = samples.map(|v| v[0]);
        *rgb = block.map(|v| v & 0xffffff);
        let first = part(block[0]);
        if block
            .iter()
            .all(|&v| v & 0x0f00_0000 == block[0] & 0x0f00_0000)
        {
            visible |= 1u16 << first as u8;
            if track && (first == Part::Display || dst.contains(&Part::Display)) {
                changed |= dst.iter().any(|&v| v != first);
            }
            *dst = [first; 8];
        } else {
            for (&word, id) in block.iter().zip(dst) {
                let p = part(word);
                visible |= 1u16 << p as u8;
                changed |= track && (*id == Part::Display) != (p == Part::Display);
                *id = p;
            }
        }
    }
    for (i, ((sample, pixel), id)) in tail.iter().zip(rest).zip(last).enumerate() {
        if CHANNELS == 2 {
            end[i] = f32::from_bits(sample[1]);
        }
        let word = sample[0];
        *pixel = word & 0xffffff;
        let p = part(word);
        visible |= 1u16 << p as u8;
        changed |= track && (*id == Part::Display) != (p == Part::Display);
        *id = p;
    }
    (visible, changed)
}

fn unpack_row(
    image: &mut Image,
    range: std::ops::Range<usize>,
    words: &[u32],
    track: bool,
) -> (u16, bool) {
    let pixels = &mut image.pixels[range.clone()];
    let ids = &mut image.ids[range.clone()];
    if image.scene_depth.is_empty() {
        unpack::<1>(words, pixels, ids, &mut [], track)
    } else {
        unpack::<2>(words, pixels, ids, &mut image.scene_depth[range], track)
    }
}

fn create<T>(f: impl FnOnce(*mut Option<T>) -> Result<()>) -> Result<T> {
    let mut object = None;
    f(&mut object)?;
    object.ok_or_else(|| Error::from_hresult(E_FAIL))
}

#[repr(C)]
struct Vertex {
    position: [f32; 3],
    normal: [f32; 3],
    color: u32,
    surface: u32, // part ID, metalness, reflection layer, thermal weight
    rotor: u32,
    zone_or_wire: u32,
}

// Matches the float4 registers of Camera in scene.hlsl.
#[repr(C)]
struct Uniforms {
    axes: [[f32; 4]; 3],
    projection: [f32; 4],
    canvas: [f32; 4],
    mode: [f32; 4],
    viewport: [f32; 4],
    shifts: [[f32; 4]; PARTS.len()],
    spins: [live::Spin; ROTORS],
    tints: [[f32; 4]; ZONES],
}

struct Targets {
    size: (usize, usize),
    ss: usize,
    requested_ss: usize,
    color: ID3D11RenderTargetView,
    depth: ID3D11DepthStencilView,
    inputs: [Option<ID3D11ShaderResourceView>; 2],
    readback: Readback,
}

// Switching airflow only changes the two native-size textures. Keep the
// supersampled scene and depth targets alive across panel transitions.
struct Readback {
    airflow: bool,
    output: ID3D11Texture2D,
    resolved: ID3D11RenderTargetView,
    staging: ID3D11Texture2D,
}

fn texture_desc(width: usize, height: usize) -> D3D11_TEXTURE2D_DESC {
    D3D11_TEXTURE2D_DESC {
        Width: width as u32,
        Height: height as u32,
        MipLevels: 1,
        ArraySize: 1,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        ..Default::default()
    }
}

impl Readback {
    fn new(device: &ID3D11Device, width: usize, height: usize, airflow: bool) -> Result<Self> {
        let single = D3D11_TEXTURE2D_DESC {
            Format: if airflow {
                DXGI_FORMAT_R32G32_UINT
            } else {
                DXGI_FORMAT_R32_UINT
            },
            ..texture_desc(width, height)
        };
        let texture = |desc: D3D11_TEXTURE2D_DESC| unsafe {
            create(|out| device.CreateTexture2D(&desc, None, Some(out)))
        };
        let output = texture(D3D11_TEXTURE2D_DESC {
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            ..single
        })?;
        let staging = texture(D3D11_TEXTURE2D_DESC {
            Usage: D3D11_USAGE_STAGING,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            ..single
        })?;
        Ok(Self {
            airflow,
            resolved: unsafe { create(|o| device.CreateRenderTargetView(&output, None, Some(o)))? },
            output,
            staging,
        })
    }
}

// Keep the same sample grid while dragging, coasting and at rest. Cover
// 100–200% DPI with a budget of 80 MiB for RGBA8 + D32 scene textures.
fn samples(width: usize, height: usize) -> usize {
    if width.saturating_mul(height) <= 80 * 1024 * 1024 / (4 * 8) && width.max(height) <= 8192 {
        2
    } else {
        1
    }
}

impl Targets {
    fn new(
        device: &ID3D11Device,
        width: usize,
        height: usize,
        requested_ss: usize,
        airflow: bool,
    ) -> Result<Self> {
        let allocate = |ss| Self::allocate(device, width, height, requested_ss, ss, airflow);
        match allocate(requested_ss) {
            Err(_) if requested_ss > 1 => allocate(1),
            result => result,
        }
    }

    fn allocate(
        device: &ID3D11Device,
        width: usize,
        height: usize,
        requested_ss: usize,
        ss: usize,
        airflow: bool,
    ) -> Result<Self> {
        let full = texture_desc(width * ss, height * ss);
        let texture = |desc: D3D11_TEXTURE2D_DESC| unsafe {
            create(|out| device.CreateTexture2D(&desc, None, Some(out)))
        };
        let rgb = texture(D3D11_TEXTURE2D_DESC {
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            BindFlags: (D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE).0 as u32,
            ..full
        })?;
        let z = texture(D3D11_TEXTURE2D_DESC {
            Format: DXGI_FORMAT_R32_TYPELESS,
            BindFlags: (D3D11_BIND_DEPTH_STENCIL | D3D11_BIND_SHADER_RESOURCE).0 as u32,
            ..full
        })?;
        let write_depth = D3D11_DEPTH_STENCIL_VIEW_DESC {
            Format: DXGI_FORMAT_D32_FLOAT,
            ViewDimension: D3D11_DSV_DIMENSION_TEXTURE2D,
            ..Default::default()
        };
        let read_depth = D3D11_SHADER_RESOURCE_VIEW_DESC {
            Format: DXGI_FORMAT_R32_FLOAT,
            ViewDimension: D3D_SRV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_SRV {
                    MostDetailedMip: 0,
                    MipLevels: 1,
                },
            },
        };
        unsafe {
            Ok(Self {
                size: (width, height),
                requested_ss,
                ss,
                color: create(|o| device.CreateRenderTargetView(&rgb, None, Some(o)))?,
                depth: create(|o| device.CreateDepthStencilView(&z, Some(&write_depth), Some(o)))?,
                inputs: [
                    Some(create(|o| {
                        device.CreateShaderResourceView(&rgb, None, Some(o))
                    })?),
                    Some(create(|o| {
                        device.CreateShaderResourceView(&z, Some(&read_depth), Some(o))
                    })?),
                ],
                readback: Readback::new(device, width, height, airflow)?,
            })
        }
    }
}

// Retain just the D3D device across tray transitions. Recreating it on
// every restore accumulates driver handles on some NVIDIA configurations.
pub(in crate::ui::twin) struct Device(ID3D11Device);

impl Device {
    pub(in crate::ui::twin) fn new() -> Result<Self> {
        let mut device = None;
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&[D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                None,
            )?;
        }
        device.map(Self).ok_or_else(|| Error::from_hresult(E_FAIL))
    }

    pub(in crate::ui::twin) fn trim(&self) -> bool {
        use windows::{Win32::Graphics::Dxgi::IDXGIDevice3, core::Interface};
        unsafe {
            if self.0.GetDeviceRemovedReason().is_err() {
                return false;
            }
            if let Ok(dxgi) = self.0.cast::<IDXGIDevice3>() {
                dxgi.Trim();
            }
        }
        true
    }
}

fn buffer(
    device: &ID3D11Device,
    bytes: usize,
    bind: D3D11_BIND_FLAG,
    initial: Option<D3D11_SUBRESOURCE_DATA>,
) -> Result<ID3D11Buffer> {
    unsafe {
        let desc = D3D11_BUFFER_DESC {
            ByteWidth: bytes as u32,
            BindFlags: bind.0 as u32,
            Usage: if initial.is_some() {
                D3D11_USAGE_IMMUTABLE
            } else {
                D3D11_USAGE_DEFAULT
            },
            ..Default::default()
        };
        create(|o| device.CreateBuffer(&desc, initial.as_ref().map(std::ptr::from_ref), Some(o)))
    }
}

// View changes can replace just the mesh, keeping the D3D pipeline,
// lighting atlas, staging textures and supersampling targets alive.
mod volume;

struct Geometry {
    density: ID3D11ShaderResourceView,
    vertices: ID3D11Buffer,
    indices: ID3D11Buffer,
    opaque: u32,
    cooler: std::ops::Range<u32>,
    rotors: Vec<Rotor>,
    sweeps: Vec<Sweep>,
    fan_layout: ch270::model::FanLayout,
    glass: Vec<(u32, [V; 3], Part)>,
}
impl Geometry {
    fn new(device: &ID3D11Device, scene: &Mesh) -> Result<Self> {
        let mut data = Vec::with_capacity(scene.faces.len() * 3);
        let mut glass = Vec::new();
        let mut opaque = 0;
        let mut cooler = 0..0;
        for transparent in [false, true] {
            for face in &scene.faces {
                if (1..255).contains(&(face.color >> 24)) != transparent {
                    continue;
                }
                // The panel shader replaces coplanar translucent wire strips.
                // Reuse the otherwise empty thermal attribute on those panes.
                let zone_or_wire = match (face.part, face.color) {
                    (Part::Case, SIDE_WIRE | ROOF_WIRE) => continue,
                    (Part::Case, SIDE_PANEL) => SIDE_WIRE,
                    (Part::Case, ROOF_PANEL) => ROOF_WIRE,
                    _ => face.zone.map_or(0, |z| z as u32 + 1),
                };
                if transparent {
                    glass.push((data.len() as u32, face.vertices, face.part));
                } else {
                    // graphics_cooler emits its heatsink, shroud and rotors
                    // contiguously. Keep them in the same static GPU buffer.
                    if face.part == Part::Gpu {
                        if cooler.is_empty() {
                            cooler.start = opaque;
                        } else {
                            debug_assert_eq!(cooler.end, opaque);
                        }
                        cooler.end = opaque + 3;
                    }
                    opaque += 3;
                }
                let finish = face.finish();
                let surface = u32::from_le_bytes([
                    face.part as u8,
                    finish.metal,
                    finish.layer,
                    face.thermal_weight(),
                ]);
                for (V(x, y, z), V(a, b, c)) in face.vertices.into_iter().zip(scene.normals(face)) {
                    data.push(Vertex {
                        position: [x, y, z],
                        normal: [a, b, c],
                        color: finish.base,
                        surface,
                        rotor: face.rotor.map_or(0, |i| u32::from(i) + 1),
                        zone_or_wire,
                    });
                }
            }
        }
        let vertices = buffer(
            device,
            size_of_val(data.as_slice()),
            D3D11_BIND_VERTEX_BUFFER,
            Some(D3D11_SUBRESOURCE_DATA {
                pSysMem: data.as_ptr().cast(),
                ..Default::default()
            }),
        )?;
        let indices = buffer(
            device,
            glass.len().max(1) * size_of::<[u32; 3]>(),
            D3D11_BIND_INDEX_BUFFER,
            None,
        )?;

        Ok(Self {
            density: volume::upload(device, scene)?,
            vertices,
            indices,
            opaque,
            cooler,
            rotors: scene.rotors.clone(),
            sweeps: Sweep::collect(scene),
            fan_layout: scene.layout,
            glass,
        })
    }
}

pub(in crate::ui::twin) struct Renderer {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    layout: ID3D11InputLayout,
    scene: Geometry,
    uniforms: ID3D11Buffer,
    geometry: ID3D11VertexShader,
    screen: ID3D11VertexShader,
    studio: ID3D11PixelShader,
    surface: ID3D11PixelShader,
    resolve: ID3D11PixelShader,
    blend: ID3D11BlendState,
    fade: ID3D11BlendState,
    write: ID3D11DepthStencilState,
    equal: ID3D11DepthStencilState,
    test: ID3D11DepthStencilState,
    targets: Option<Targets>,
}

impl Drop for Renderer {
    fn drop(&mut self) {
        // The immediate context holds references to bound buffers and
        // shaders. Release these even when rendering stops for the tray.
        unsafe {
            self.context.ClearState();
            self.context.Flush();
        }
    }
}

impl Renderer {
    pub(in crate::ui::twin) fn adapter_name(&self) -> Result<String> {
        use windows::{Win32::Graphics::Dxgi::IDXGIDevice, core::Interface};
        let name = unsafe {
            self.device
                .cast::<IDXGIDevice>()?
                .GetAdapter()?
                .GetDesc()?
                .Description
        };
        let end = name.iter().position(|&ch| ch == 0).unwrap_or(name.len());
        Ok(String::from_utf16_lossy(&name[..end]))
    }

    pub(in crate::ui::twin) fn new(adapter: &Device, scene: &Mesh) -> Result<Self> {
        let device = adapter.0.clone();
        let context = unsafe { device.GetImmediateContext()? };
        let scene = Geometry::new(&device, scene)?;
        let uniforms = buffer(
            &device,
            size_of::<Uniforms>(),
            D3D11_BIND_CONSTANT_BUFFER,
            None,
        )?;
        let attr = |semantic, format, offset| D3D11_INPUT_ELEMENT_DESC {
            SemanticName: semantic,
            Format: format,
            AlignedByteOffset: offset,
            ..Default::default()
        };
        let attributes = [
            attr(s!("POSITION"), DXGI_FORMAT_R32G32B32_FLOAT, 0),
            attr(s!("NORMAL"), DXGI_FORMAT_R32G32B32_FLOAT, 12),
            attr(s!("COLOR"), DXGI_FORMAT_R32_UINT, 24),
            attr(s!("SURFACE"), DXGI_FORMAT_R32_UINT, 28),
            attr(s!("ROTOR"), DXGI_FORMAT_R32_UINT, 32),
            attr(s!("ZONE"), DXGI_FORMAT_R32_UINT, 36),
        ];
        let geometry_code = include_bytes!(concat!(env!("OUT_DIR"), "/geometry.cso"));
        let vertex =
            |code: &[u8]| unsafe { create(|o| device.CreateVertexShader(code, None, Some(o))) };
        let pixel =
            |code: &[u8]| unsafe { create(|o| device.CreatePixelShader(code, None, Some(o))) };
        let depth = |mask, comparison| unsafe {
            let desc = D3D11_DEPTH_STENCIL_DESC {
                DepthEnable: true.into(),
                DepthFunc: comparison,
                DepthWriteMask: mask,
                ..Default::default()
            };
            create(|o| device.CreateDepthStencilState(&desc, Some(o)))
        };
        let mut blending = D3D11_BLEND_DESC::default();
        blending.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
            BlendEnable: true.into(),
            SrcBlend: D3D11_BLEND_SRC_ALPHA,
            DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
            BlendOp: D3D11_BLEND_OP_ADD,
            SrcBlendAlpha: D3D11_BLEND_ZERO,
            DestBlendAlpha: D3D11_BLEND_ONE,
            BlendOpAlpha: D3D11_BLEND_OP_ADD,
            RenderTargetWriteMask: 7,
        };
        let mut fading = blending;
        fading.RenderTarget[0].SrcBlend = D3D11_BLEND_BLEND_FACTOR;
        fading.RenderTarget[0].DestBlend = D3D11_BLEND_INV_BLEND_FACTOR;
        let raster = D3D11_RASTERIZER_DESC {
            CullMode: D3D11_CULL_NONE,
            FillMode: D3D11_FILL_SOLID,
            DepthClipEnable: true.into(),
            ScissorEnable: true.into(),
            ..Default::default()
        };
        unsafe {
            let state = create(|o| device.CreateRasterizerState(&raster, Some(o)))?;
            context.RSSetState(&state);
            context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            context.VSSetConstantBuffers(0, Some(&[Some(uniforms.clone())]));
            // The context owns these immutable bindings until ClearState.
            // Six vertically stacked maps, no runtime filtering passes.
            let atlas = D3D11_TEXTURE2D_DESC {
                Width: super::lighting::SIZE as u32,
                Height: (super::lighting::SIZE * 6) as u32,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                Usage: D3D11_USAGE_IMMUTABLE,
                ..Default::default()
            };
            let initial = D3D11_SUBRESOURCE_DATA {
                pSysMem: super::lighting::PROBE.as_ptr().cast(),
                SysMemPitch: atlas.Width * 4,
                ..Default::default()
            };
            let probe = create(|o| device.CreateTexture2D(&atlas, Some(&initial), Some(o)))?;
            let srv = create(|o| device.CreateShaderResourceView(&probe, None, Some(o)))?;
            let sampler = D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_LINEAR_MIP_POINT,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                ComparisonFunc: D3D11_COMPARISON_NEVER,
                MaxLOD: 3.,
                MaxAnisotropy: 1,
                ..Default::default()
            };
            let linear = create(|o| device.CreateSamplerState(&sampler, Some(o)))?;
            context.VSSetShaderResources(2, Some(&[Some(srv)]));
            context.PSSetSamplers(0, Some(&[Some(linear.clone())]));
            context.VSSetSamplers(0, Some(&[Some(linear)]));
            context.PSSetConstantBuffers(0, Some(&[Some(uniforms.clone())]));
            Ok(Self {
                layout: create(|o| device.CreateInputLayout(&attributes, geometry_code, Some(o)))?,
                geometry: vertex(geometry_code)?,
                screen: vertex(include_bytes!(concat!(env!("OUT_DIR"), "/screen.cso")))?,
                studio: pixel(include_bytes!(concat!(env!("OUT_DIR"), "/studio.cso")))?,
                surface: pixel(include_bytes!(concat!(env!("OUT_DIR"), "/surface.cso")))?,
                resolve: pixel(include_bytes!(concat!(env!("OUT_DIR"), "/resolve.cso")))?,
                blend: create(|o| device.CreateBlendState(&blending, Some(o)))?,
                fade: create(|o| device.CreateBlendState(&fading, Some(o)))?,
                write: depth(D3D11_DEPTH_WRITE_MASK_ALL, D3D11_COMPARISON_GREATER)?,
                equal: depth(D3D11_DEPTH_WRITE_MASK_ZERO, D3D11_COMPARISON_EQUAL)?,
                test: depth(D3D11_DEPTH_WRITE_MASK_ZERO, D3D11_COMPARISON_GREATER)?,
                scene,
                uniforms,
                device,
                context,
                targets: None,
            })
        }
    }

    pub(in crate::ui::twin) fn replace_scene(&mut self, scene: &Mesh) -> Result<()> {
        self.scene = Geometry::new(&self.device, scene)?;
        Ok(())
    }

    fn glass_order(&self, proj: &Projection) -> Vec<[u32; 3]> {
        let mut order: Vec<_> = self
            .scene
            .glass
            .iter()
            .map(|&(i, vertices, part)| {
                let offset = proj.offset(part);
                let z = vertices.map(|p| proj.point(p + offset).2);
                (z[0] + z[1] + z[2], i)
            })
            .collect();
        order.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        order.into_iter().map(|(_, i)| [i, i + 1, i + 2]).collect()
    }

    pub(in crate::ui::twin) fn render(
        &mut self,
        cam: Camera,
        focus: Part,
        width: usize,
        height: usize,
        quick: bool,
        frame: live::Frame,
    ) -> Result<Image> {
        let mut image = Image::default();
        self.draw(
            RenderKey {
                quality: Quality::default(),
                camera: cam,
                selected: focus,
                width,
                height,
                quick,
                spinning: false,
                airflow: false,
                frame,
            },
            None,
            &mut image,
        )?;
        Ok(image)
    }

    pub(in crate::ui::twin) fn draw(
        &mut self,
        key: RenderKey,
        last: Option<RenderKey>,
        image: &mut Image,
    ) -> Result<()> {
        let RenderKey {
            camera: cam,
            selected: focus,
            width,
            height,
            frame,
            ..
        } = key;
        // Retain the successful fallback when the driver could not allocate 2x2.
        let requested_ss = if key.quality == Quality::Eco {
            1
        } else {
            samples(width, height)
        };
        let resized = self
            .targets
            .as_ref()
            .is_none_or(|t| t.size != (width, height) || t.requested_ss != requested_ss);
        if resized {
            self.targets = None;
            self.targets = Some(Targets::new(
                &self.device,
                width,
                height,
                requested_ss,
                key.airflow,
            )?);
        }
        let mut refresh = resized;
        if let Some(t) = &mut self.targets
            && t.readback.airflow != key.airflow
        {
            t.readback = Readback::new(&self.device, width, height, key.airflow)?;
            refresh = true;
        }
        let t = self
            .targets
            .as_ref()
            .ok_or_else(|| Error::from_hresult(E_FAIL))?;
        let ss = t.ss;
        let readback = &t.readback;
        let (w, h) = (width * ss, height * ss);
        let proj = Projection::new(cam, w, h);
        let full = Rect::full(width, height);
        let dirty = if !refresh && (image.width, image.height) == (width, height) {
            Sweep::changed(&self.scene.sweeps, last, key, &proj, ss)
        } else {
            full
        };
        if dirty.empty() {
            return Ok(());
        }
        // Depth is cleared every frame. Draw a halo beyond the resolve box
        // so every offset sampled by the contact shadows has current depth.
        let rect = |r: Rect, scale: usize| RECT {
            left: (r.x0 * scale) as i32,
            top: (r.y0 * scale) as i32,
            right: (r.x1 * scale) as i32,
            bottom: (r.y1 * scale) as i32,
        };
        let guard = dirty.expand(Sweep::guard(h).div_ceil(ss), width, height);
        let axis = |V(x, y, z): V| [x, y, z, 0.];
        let params = Uniforms {
            axes: [
                [
                    proj.right.0,
                    proj.right.1,
                    proj.right.2,
                    f32::from(self.scene.rotors.len() == 1),
                ],
                axis(proj.up),
                [proj.eye.0, proj.eye.1, proj.eye.2, proj.isolation()],
            ],
            projection: [proj.width, proj.height, proj.scale, DIST],
            canvas: [w as f32, h as f32, ss as f32, focus as u8 as f32],
            mode: [
                proj.perspective,
                proj.spread.max(proj.isolation()),
                super::lens(cam).floor,
                match key.quality {
                    Quality::Eco => 0.,
                    Quality::Balanced => 1.,
                    Quality::High => 2.,
                },
            ],
            viewport: [WIDTH as f32, HEIGHT as f32, cam.zoom, proj.emphasis],
            shifts: PARTS.map(|p| {
                let V(x, y, z) = proj.offset(p);
                [x, y, z, proj.hidden(p) as u8 as f32]
            }),
            spins: frame.spins(&self.scene.rotors),
            tints: frame.tints.map(|t| {
                t.map_or([0.; 4], |rgb| {
                    [
                        (rgb >> 16) as f32,
                        ((rgb >> 8) & 255) as f32,
                        (rgb & 255) as f32,
                        1.,
                    ]
                })
            }),
        };
        let viewport = |w, h| D3D11_VIEWPORT {
            Width: w as f32,
            Height: h as f32,
            MaxDepth: 1.,
            ..Default::default()
        };
        let indices = self.glass_order(&proj);
        let ctx = &self.context;
        unsafe {
            // The buffers match the exact sizes of params and indices. D3D11
            // copies the source bytes during UpdateSubresource.
            ctx.UpdateSubresource(
                &self.uniforms,
                0,
                None,
                std::ptr::from_ref(&params).cast(),
                0,
                0,
            );
            ctx.RSSetViewports(Some(&[viewport(w, h)]));
            ctx.RSSetScissorRects(Some(&[rect(guard, ss)]));
            let color = [Some(t.color.clone())];
            ctx.OMSetRenderTargets(Some(&color), None);
            ctx.IASetInputLayout(None);
            ctx.VSSetShader(&self.screen, None);
            ctx.PSSetShader(&self.studio, None);
            ctx.Draw(3, 0);

            ctx.ClearDepthStencilView(&t.depth, D3D11_CLEAR_DEPTH.0, 0., 0);
            ctx.OMSetRenderTargets(Some(&color), &t.depth);
            ctx.OMSetDepthStencilState(&self.write, 0);
            ctx.IASetInputLayout(&self.layout);
            ctx.IASetVertexBuffers(
                0,
                1,
                Some(&Some(self.scene.vertices.clone())),
                Some(&(size_of::<Vertex>() as u32)),
                Some(&0),
            );
            ctx.VSSetShader(&self.geometry, None);
            ctx.PSSetShaderResources(3, Some(&[Some(self.scene.density.clone())]));
            ctx.PSSetShader(&self.surface, None);
            let cooler = &self.scene.cooler;
            if proj.fading_cooler() && !cooler.is_empty() {
                // Render the board first. A depth-only pass finds the front
                // surface of the moving assembly so each pixel blends once,
                // without an extra render target or intermediate readback.
                ctx.Draw(cooler.start, 0);
                ctx.Draw(self.scene.opaque - cooler.end, cooler.end);
                ctx.OMSetRenderTargets(None, &t.depth);
                ctx.PSSetShader(None, None);
                ctx.Draw(cooler.end - cooler.start, cooler.start);
                ctx.OMSetRenderTargets(Some(&color), &t.depth);
                ctx.PSSetShaderResources(3, Some(&[Some(self.scene.density.clone())]));
                ctx.PSSetShader(&self.surface, None);
                ctx.OMSetDepthStencilState(&self.equal, 0);
                ctx.OMSetBlendState(&self.fade, Some(&[proj.cooler_opacity; 4]), u32::MAX);
                ctx.Draw(cooler.end - cooler.start, cooler.start);
                ctx.OMSetBlendState(None, None, u32::MAX);
            } else {
                ctx.Draw(self.scene.opaque, 0);
            }

            if !indices.is_empty() {
                ctx.UpdateSubresource(&self.scene.indices, 0, None, indices.as_ptr().cast(), 0, 0);
                ctx.IASetIndexBuffer(&self.scene.indices, DXGI_FORMAT_R32_UINT, 0);
                ctx.OMSetDepthStencilState(&self.test, 0);
                ctx.OMSetBlendState(&self.blend, None, u32::MAX);
                ctx.DrawIndexed(indices.len() as u32 * 3, 0, 0);
                ctx.OMSetBlendState(None, None, u32::MAX);
            }

            ctx.PSSetShaderResources(3, Some(&[None]));
            ctx.RSSetViewports(Some(&[viewport(width, height)]));
            ctx.RSSetScissorRects(Some(&[rect(dirty, 1)]));
            ctx.OMSetRenderTargets(Some(&[Some(readback.resolved.clone())]), None);
            ctx.IASetInputLayout(None);
            ctx.VSSetShader(&self.screen, None);
            ctx.PSSetShaderResources(0, Some(&t.inputs));
            ctx.PSSetShader(&self.resolve, None);
            ctx.Draw(3, 0);
            ctx.PSSetShaderResources(0, Some(&[None, None]));
            ctx.OMSetRenderTargets(None, None);
            let area = D3D11_BOX {
                left: dirty.x0 as u32,
                top: dirty.y0 as u32,
                front: 0,
                right: dirty.x1 as u32,
                bottom: dirty.y1 as u32,
                back: 1,
            };
            ctx.CopySubresourceRegion(
                &readback.staging,
                0,
                area.left,
                area.top,
                0,
                &readback.output,
                0,
                Some(&area),
            );

            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            ctx.Map(&readback.staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            // RowPitch may include padding between rows. Use only the valid
            // texels of each row, never the padding at the end of a texture.
            let stride = mapped.RowPitch as usize;
            let channels = if readback.airflow { 2 } else { 1 };
            let row_words = width * channels;
            if mapped.pData.is_null()
                || stride < row_words * size_of::<u32>()
                || !mapped.pData.cast::<u32>().is_aligned()
                || !stride.is_multiple_of(4)
            {
                ctx.Unmap(&readback.staging, 0);
                return Err(Error::from_hresult(E_FAIL));
            }
            // A staging texture retains the last complete frame outside the
            // copied rectangle. Each texel starts with the packed ID and RGB.
            // Decode from a contiguous row at a time, respecting RowPitch.
            // A spinning fan normally has no overlap with the LED strip.
            let mut rebuild = dirty == full;
            let row = |y: usize| {
                std::slice::from_raw_parts(
                    mapped.pData.byte_add(y * stride).cast::<u32>(),
                    row_words,
                )
            };
            if !rebuild {
                for y in dirty.y0..dirty.y1 {
                    let i = y * width;
                    let range = i + dirty.x0..i + dirty.x1;
                    let (mask, changed) = unpack_row(
                        image,
                        range,
                        &row(y)[dirty.x0 * channels..dirty.x1 * channels],
                        true,
                    );
                    image.visible |= mask;
                    if changed {
                        rebuild = true;
                        break;
                    }
                }
            }
            if rebuild {
                let mut out = prepare(std::mem::take(image), key, self.scene.fan_layout);
                out.depth_sample = 0.5 / ss as f32;
                let shift = proj.offset(Part::Display);
                let plane = 111.8 + shift.2;
                let denom = proj.eye.2 * DIST - proj.perspective * plane;
                for y in 0..height {
                    let r = y * width..(y + 1) * width;
                    let words = row(y);
                    let (mask, _) = unpack_row(&mut out, r, words, false);
                    out.visible |= mask;
                    if mask & DISPLAY_BIT == 0 {
                        continue;
                    }
                    out.display_row(
                        y,
                        &proj,
                        ss,
                        key.quick,
                        |x, y| part(row(y)[x * channels]),
                        |x, px, py| {
                            if words[x * channels] & (16 << 24) == 0 || denom.abs() <= 0.0001 {
                                return f32::NAN;
                            }
                            let u = (px - proj.width) / proj.scale;
                            let v = (proj.height - py) / proj.scale;
                            1. + (plane - proj.right.2 * u - proj.up.2 * v) / denom
                        },
                    );
                }
                *image = annotate(out, &proj, ss);
            } else {
                restore_display(image, dirty, |x, y| row(y)[x * channels]);
                image.locate_labels(&proj, ss);
            }
            ctx.Unmap(&readback.staging, 0);
            self.device.GetDeviceRemovedReason()?;
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::twin::Angle;
    use std::time::Instant;

    #[test]
    fn blade_updates_keep_the_overlay_until_the_strip_is_touched() {
        let mut image = Image {
            width: 3,
            height: 3,
            pixels: vec![0; 9],
            display_rows: 1..2,
            spots: vec![super::super::Spot {
                pixel: 3,
                base: 0,
                column: 0,
                digit: 0,
                bit: 1,
                coverage: 256,
            }],
            base_edge: vec![(4, 0), (5, 0)],
            ..Default::default()
        };
        let led = Some([8, 0, 0, 0]);
        image.update(led, true);
        let lit = image.pixels.clone();
        assert_ne!(lit[3], 0);
        assert_ne!(lit[4], 0);
        for y in [0, 2] {
            let band = Rect {
                x0: 0,
                x1: 3,
                y0: y,
                y1: y + 1,
            };
            restore_display(&mut image, band, |_, _| panic!("read outside the strip"));
            assert_eq!(image.display_overlay, Some((led, true)));
        }

        // A partial GPU copy overwrites two of the three lit pixels.
        let overlap = Rect {
            x0: 0,
            x1: 2,
            y0: 1,
            y1: 2,
        };
        image.pixels[3..5].fill(0x123456);
        restore_display(&mut image, overlap, |_, _| 0x80123456);
        assert!(image.display_overlay.is_none());
        image.update(led, true);
        assert_eq!(image.pixels, lit);
        image.update(None, false);
        assert_eq!(&image.pixels[3..6], &[0x123456, 0x123456, 0]);
    }

    #[test]
    fn readback_chunks_preserve_ids_led_changes_and_tail_pixels() {
        for width in 1..=35 {
            for id in 0..16 {
                for flat in [true, false] {
                    let words: Vec<u32> = (0..width)
                        .map(|x| {
                            let face = if flat { id } else { (x + id) & 15 };
                            ((face as u32) << 24) | (((x & 1) as u32) << 28) | (x as u32 * 7139)
                        })
                        .collect();
                    let mut colors = vec![0; width];
                    let mut ids = vec![Part::Empty; width];
                    let expected: Vec<Part> = words.iter().map(|&v| part(v)).collect();
                    let mask = expected.iter().fold(0, |m, p| m | 1u16 << (*p as u8));
                    assert_eq!(
                        unpack::<1>(&words, &mut colors, &mut ids, &mut [], true),
                        (mask, expected.contains(&Part::Display))
                    );
                    assert_eq!(ids, expected);
                    assert!(colors.iter().zip(&words).all(|(&a, &b)| a == b & 0xffffff));
                    assert_eq!(
                        unpack::<1>(&words, &mut colors, &mut ids, &mut [], true),
                        (mask, false)
                    );
                    let x = width / 2;
                    ids[x] = if ids[x] == Part::Display {
                        Part::Case
                    } else {
                        Part::Display
                    };
                    assert_eq!(
                        unpack::<1>(&words, &mut colors, &mut ids, &mut [], true),
                        (mask, true)
                    );
                }
            }
        }
    }

    #[test]
    fn airflow_unpack_preserves_depth_ids_and_partial_row_boundaries() {
        // Exercise both the eight-pixel path and a tail with the LED flag.
        let mut image = Image {
            pixels: vec![0; 13],
            ids: vec![Part::Empty; 13],
            scene_depth: vec![-1.; 13],
            ..Default::default()
        };
        let mut words = Vec::new();
        for i in 0..11 {
            let id = if i == 10 { 11 | 16 } else { i };
            words.extend([(id << 24) | i, (i as f32 / 8.).to_bits()]);
        }
        let (mask, changed) = unpack_row(&mut image, 1..12, &words, true);
        assert!(changed && mask & DISPLAY_BIT != 0);
        assert!(!unpack_row(&mut image, 1..12, &words, true).1);
        for i in 0..11 {
            assert_eq!(image.pixels[1 + i], i as u32);
            assert_eq!(
                image.ids[1 + i],
                if i == 10 { Part::Display } else { PARTS[i] }
            );
            assert_eq!(image.scene_depth[1 + i], i as f32 / 8.);
        }
        assert_eq!(image.scene_depth[0], -1.);
        assert_eq!(image.scene_depth[12], -1.);
    }

    #[test]
    #[ignore = "requires a D3D11 adapter, no sensors or HID"]
    fn airflow_readback_matches_packed_frame_and_updates_depth() -> Result<()> {
        let mesh = ch270::chassis::case();
        let adapter = Device::new()?;
        let mut renderer = Renderer::new(&adapter, &mesh)?;
        let digits = Some([44, 36, 2, 1105]);
        for quality in [Quality::Eco, Quality::Balanced] {
            let packed = RenderKey {
                camera: Camera::default(),
                selected: Part::Empty,
                width: 697,
                height: 459,
                quick: false,
                spinning: true,
                airflow: false,
                quality,
                frame: Default::default(),
            };
            let mut image = Image::default();
            renderer.draw(packed, None, &mut image)?;
            image.update(digits, true);
            assert!(image.scene_depth.is_empty());
            let rgb = image.pixels.clone();
            let ids = image.ids.clone();
            let scene = renderer.targets.as_ref().unwrap().depth.clone();
            let fog = RenderKey {
                airflow: true,
                ..packed
            };
            renderer.draw(fog, Some(packed), &mut image)?;
            image.update(digits, true);
            let target = renderer.targets.as_ref().unwrap();
            assert_eq!(scene, target.depth);
            assert!(image.pixels == rgb && image.ids == ids);
            assert_eq!(image.depth_sample, 0.5 / target.ss as f32);
            assert_eq!(image.scene_depth.len(), fog.width * fog.height);
            assert_eq!(image.scene_depth[0], 0.);

            // Match the software rasterizer's supersampling grid for comparison.
            let cpu = super::super::Software::default().render(
                &mesh,
                RenderKey {
                    spinning: target.ss == 1,
                    ..fog
                },
            );
            let mut count = 0;
            let mut close = 0;
            for (&z, &reference) in image.scene_depth.iter().zip(&cpu.scene_depth) {
                if reference > 0. {
                    count += 1;
                    close += usize::from((z - reference).abs() < 0.001);
                }
            }
            assert!(
                count > 1000 && close * 100 > count * 98,
                "{close}/{count} depth samples"
            );

            // Partial blade readback must update depth as well as color.
            let mut moved = fog;
            moved.frame.phases.fill(0.42);
            renderer.draw(moved, Some(fog), &mut image)?;
            let mut full = Image::default();
            renderer.draw(moved, None, &mut full)?;
            image.update(digits, true);
            full.update(digits, true);
            assert!(image.scene_depth == full.scene_depth);
            assert!(image.pixels == full.pixels && image.ids == full.ids);
            renderer.draw(packed, Some(moved), &mut image)?;
            image.update(digits, true);
            assert!(image.scene_depth.is_empty());
            assert!(image.pixels == rgb && image.ids == ids);
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires a D3D11 adapter, no sensors or HID"]
    fn changing_quality_rebuilds_pixels_and_keeps_the_same_camera() {
        use crate::ui::twin::View;
        let mut view = View::new(true);
        let mut presets = Vec::new();
        for (quality, ss) in [
            (Quality::Balanced, 2),
            (Quality::High, 2),
            (Quality::Eco, 1),
            (Quality::Balanced, 2),
        ] {
            let settings = ch270::model::Settings {
                quality,
                ..Default::default()
            };
            view.synchronize(&settings, &Default::default(), true);
            view.draw(960, 632, None, Some([44, 36, 2, 1105]), |img| {
                assert_eq!(img.pick(430, 537, false), Part::Display);
                assert!(!img.spots.is_empty() && !img.base_edge.is_empty());
                presets.push((img.pixels.clone(), img.ids.clone()));
            });
            assert_eq!(
                view.cache
                    .borrow()
                    .renderer
                    .as_ref()
                    .unwrap()
                    .targets
                    .as_ref()
                    .unwrap()
                    .ss,
                ss
            );
        }
        assert!(presets[0].0 != presets[1].0 && presets[1].0 != presets[2].0);
        assert!(presets[0].1 == presets[1].1);
        assert!(presets[0] == presets[3]);
    }

    #[test]
    #[ignore = "requires a D3D11 adapter, no sensors or HID"]
    fn detail_changes_keep_targets_and_refresh_hits_and_readings() {
        use crate::ui::twin::View;
        let mut view = View::new(true);
        let draw = |view: &View| {
            view.draw(960, 632, None, Some([44, 36, 2, 1105]), |_| {});
            let cache = view.cache.borrow();
            assert!(cache.mesh.is_none());
            let gpu = cache.renderer.as_ref().unwrap();
            let targets = gpu.targets.as_ref().unwrap();
            assert_eq!(
                targets.readback.airflow,
                !cache.image.scene_depth.is_empty()
            );
            (
                (targets.color.clone(), targets.depth.clone()),
                gpu.scene.vertices.clone(),
                targets.readback.staging.clone(),
                targets.readback.airflow,
            )
        };
        let (target, original, mut staging, mut airflow) = draw(&view);
        assert!(!airflow);
        let before = view.cache.borrow().image.pixels.clone();
        for part in [Part::Cpu, Part::Gpu, Part::Board, Part::Bottom, Part::Psu] {
            view.inspect(part, 0, 0);
            let (current, buffer, next, uses_depth) = draw(&view);
            // The native readback must change format exactly when the card
            // needs depth. Retain both supersampled targets across all views.
            assert_eq!(uses_depth, part == Part::Gpu);
            assert_eq!(staging == next, airflow == uses_depth);
            staging = next;
            airflow = uses_depth;
            assert_eq!(target, current);
            assert_ne!(buffer, original);
            view.zoom(120, 400, 200);
            let (zoomed, vertices, readback, mode) = draw(&view);
            assert_eq!(zoomed, target);
            assert_eq!(vertices, buffer);
            assert_eq!(readback, staging);
            assert_eq!(mode, airflow);
            let cache = view.cache.borrow();
            match part {
                Part::Cpu => assert!(cache.image.cpu_pins.iter().all(Option::is_some)),
                Part::Gpu => assert!(cache.image.gpu_pins.iter().all(Option::is_some)),
                Part::Board => assert_eq!(cache.image.board_tags.len(), 5),
                _ => assert!(cache.image.ids.contains(&part)),
            }
        }
        view.reset();
        let (home, _, readback, mode) = draw(&view);
        assert_eq!(home, target);
        assert_eq!(readback, staging);
        assert!(!mode);
        let cache = view.cache.borrow();
        assert_eq!(cache.image.pixels, before);
        assert!(!cache.image.spots.is_empty());
        assert_eq!(cache.image.pick(430, 537, false), Part::Display);
    }

    #[test]
    fn vertex_and_shader_layout_match() {
        assert_eq!(size_of::<Vertex>(), 40);
        assert_eq!(ROTORS, 11);
        assert_eq!(ZONES, 14);
        assert_eq!(size_of::<Uniforms>(), (23 + ROTORS * 2 + 14) * 16);
        for (i, part) in PARTS.iter().enumerate() {
            assert_eq!(*part as usize, i);
        }
    }

    #[test]
    fn sample_budget_covers_common_windows_scales() {
        for pair in [
            (960, 632),
            (1200, 790),
            (1440, 948),
            (1680, 1106),
            (1920, 1264),
        ] {
            assert_eq!(samples(pair.0, pair.1), 2);
        }
        assert_eq!(samples(2400, 1580), 1);
        assert_eq!(samples(8193, 32), 1);
    }

    #[test]
    #[ignore = "requires a D3D11 adapter, no sensors or HID"]
    fn dragging_and_resting_resolve_the_same_image() -> Result<()> {
        let device = Device::new()?;
        let mut renderer = Renderer::new(&device, &ch270::chassis::case())?;
        let frame = live::Frame {
            phases: [0.47; ROTORS],
            ..Default::default()
        };
        for (w, h) in [(1200, 790), (1440, 948), (1920, 1264)] {
            let cam = Camera {
                yaw: 0.61,
                pitch: 0.32,
                ..Default::default()
            };
            let mut moving = renderer.render(cam, Part::Empty, w, h, true, frame)?;
            assert_eq!(renderer.targets.as_ref().unwrap().ss, 2);
            let mut still = renderer.render(cam, Part::Empty, w, h, false, frame)?;
            assert!(!moving.spots.is_empty());
            for img in [&mut moving, &mut still] {
                img.update(Some([44, 36, 2, 1105]), false);
            }
            assert!(
                moving.pixels == still.pixels,
                "drag quality changed at {w}x{h}"
            );
            assert!(moving.ids == still.ids);
            assert_eq!(moving.anchors, still.anchors);
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires a real D3D11 adapter, no sensors or HID"]
    fn spinning_regions_match_full_redraw_including_leds_and_hits() -> Result<()> {
        let scene = ch270::chassis::case();
        let adapter = Device::new()?;
        let mut renderer = Renderer::new(&adapter, &scene)?;
        let mut area = 0;
        for (width, height, angle, yaw, pitch, exploded) in [
            (1200, 790, Angle::Orbit, 0.44, 0.25, false),
            (697, 459, Angle::Orbit, -1.2, -0.83, false),
            (697, 459, Angle::Orbit, 0.96, 0.22, true),
            (
                697,
                459,
                Angle::Left,
                -std::f32::consts::FRAC_PI_2,
                0.,
                false,
            ),
            (697, 459, Angle::Top, 0., std::f32::consts::FRAC_PI_2, false),
            (1440, 948, Angle::Orbit, -0.16, 0.5, false),
        ] {
            let camera = Camera {
                angle,
                yaw,
                pitch,
                exploded,
                ..Default::default()
            };
            for quality in [Quality::Eco, Quality::Balanced, Quality::High] {
                let mut key = RenderKey {
                    quality,
                    camera,
                    selected: Part::Empty,
                    width,
                    height,
                    quick: false,
                    spinning: true,
                    airflow: false,
                    frame: Default::default(),
                };
                let mut image = Image::default();
                renderer.draw(key, None, &mut image)?;
                image.update(Some([38, 34, 7, 1030]), true);
                for i in 0..5 {
                    let last = key;
                    match i {
                        0 => {
                            key.frame.phases[0] = 0.28;
                            key.frame.phases[ROTORS - 1] = 0.52;
                        }
                        1 => key.frame.phases[4] = 1.3,
                        2 => key.frame.phases.fill(2.14),
                        3 => key.frame.phases[0] = 2.32,
                        _ => key.frame.tints[0] = Some(0xf8a529),
                    }
                    if width == 1200 && i == 0 && quality == Quality::Balanced {
                        let ss = renderer.targets.as_ref().unwrap().ss;
                        let proj = Projection::new(camera, width * ss, height * ss);
                        let r = Sweep::changed(&renderer.scene.sweeps, Some(last), key, &proj, ss);
                        area = (r.x1 - r.x0) * (r.y1 - r.y0);
                        assert!(area > 0 && area < width * height / 4);
                    }
                    renderer.draw(key, Some(last), &mut image)?;
                    let mut reference = Image::default();
                    renderer.draw(key, None, &mut reference)?;
                    // Keep identical LEDs across one partial repaint and a full one.
                    let digits = (i != 1).then_some([44, 39, 2, 1105]);
                    image.update(digits, i == 1);
                    reference.update(digits, i == 1);
                    assert_eq!(image.anchors, reference.anchors);
                    assert!(
                        image.ids == reference.ids,
                        "{quality:?} / {width} / {angle:?} / {i}: different picking surfaces"
                    );
                    let mismatch = image
                        .pixels
                        .iter()
                        .zip(&reference.pixels)
                        .filter(|(a, b)| a != b)
                        .count();
                    assert_eq!(
                        mismatch, 0,
                        "{quality:?} / {width} / {angle:?} / {i}: stale pixels"
                    );
                }
            }
        }
        println!("Fan-only transfer: {} bytes at 1200x790", area * 4);
        Ok(())
    }

    #[test]
    #[ignore = "requires a real D3D11 adapter, no sensors or HID"]
    fn idle_device_reopens_without_losing_picking() {
        let mut view = crate::ui::twin::View::new(true);
        for _ in 0..3 {
            view.draw(WIDTH as usize, HEIGHT as usize, None, None, |image| {
                assert_eq!(image.pick(430, 537, false), Part::Display);
            });
            assert!(view.using_gpu());
            // A delayed timer arriving on an active scene is harmless.
            view.release_idle_device();
            assert!(view.cache.borrow().device.is_some());
            view.suspend();
            view.release_idle_device();
            let cache = view.cache.borrow();
            assert!(cache.device.is_none() && cache.renderer.is_none());
        }
    }

    #[test]
    #[ignore = "requires a real D3D11 adapter, no sensors or HID"]
    fn hardware_matches_software() -> Result<()> {
        // Exercise the full constant buffer, including the last case-fan
        // channel and the independent PSU illustration.
        let mut layout = ch270::model::FanLayout::default();
        layout.positions[ch270::model::FanSlot::SideMiddle as usize].installed = true;
        let mesh = ch270::chassis::case_with(layout);
        assert_eq!(mesh.rotors.len(), ROTORS);
        let adapter = Device::new()?;
        let mut renderer = Renderer::new(&adapter, &mesh)?;
        println!("D3D11: {}", renderer.adapter_name()?);
        let (w, h) = (WIDTH as usize, HEIGHT as usize);
        for (angle, exploded, quick, part) in [
            (Angle::Orbit, false, false, Part::Empty),
            (Angle::Orbit, false, false, Part::Bottom),
            (Angle::Orbit, true, false, Part::Gpu),
            (Angle::Orbit, true, true, Part::Gpu),
            (Angle::Top, false, false, Part::Psu),
            (Angle::Left, false, false, Part::Side),
            (Angle::Orbit, false, true, Part::Empty),
            (Angle::Orbit, false, false, Part::Cpu),
            (Angle::Orbit, false, true, Part::Cpu),
            (Angle::Orbit, true, false, Part::Cpu),
            (Angle::Orbit, false, false, Part::Board),
            (Angle::Orbit, false, false, Part::Memory),
            (Angle::Orbit, false, false, Part::Storage),
            (Angle::Orbit, false, true, Part::Storage),
            (Angle::Orbit, false, false, Part::Gpu),
            (Angle::Orbit, false, true, Part::Gpu),
        ] {
            let mut camera = Camera {
                angle,
                exploded,
                ..Default::default()
            };
            if matches!(
                part,
                Part::Board | Part::Memory | Part::Storage | Part::Gpu | Part::Cpu | Part::Bottom
            ) && !exploded
            {
                let mut v = crate::ui::twin::View::default();
                v.inspect(part, 0, 0);
                if part == Part::Cpu && quick {
                    v.toggle_lid();
                }
                if part == Part::Gpu && quick {
                    v.toggle_gpu();
                }
                if part == Part::Storage && quick {
                    v.flip_board();
                }
                camera = v.camera;
            }
            if part == Part::Cpu && exploded {
                camera.pitch = 0.68;
                camera.emphasis = 0.55;
                camera.lens = Some(crate::ui::twin::motion::Lens {
                    scale: 1.26,
                    perspective: 0.48,
                    spread: 0.32,
                    floor: 0.65,
                });
            }
            if part == Part::Gpu && exploded && quick {
                // Exercise the depth-only cooler pass and compare its
                // blended shading and underlying pick IDs with software.
                camera = Camera {
                    yaw: 1.45,
                    pitch: -0.07,
                    zoom: 1.98,
                    offset: (-182., 7.),
                    card: 0.5,
                    pcb: 0.5,
                    ..Default::default()
                };
            }
            let frame = if angle == Angle::Orbit && part == Part::Empty && !quick {
                live::Frame::default()
            } else {
                live::Frame {
                    phases: [0.28, 1.45, 0., 0.76, 2.8, 0.52, 2., 0.1, 3.1, 1.38, 0.33],
                    tints: [
                        0xf34b40, 0x00c9a7, 0xffb02e, 0x269cea, 0x00c9a7, 0xffb02e, 0x269cea,
                        0x00c9a7, 0xffb02e, 0xf34b40, 0xf34b40, 0xffb02e, 0x269cea, 0x00c9a7,
                    ]
                    .map(Some),
                }
            };
            let mut gpu = renderer.render(camera, part, w, h, quick, frame)?;
            let cpu = super::super::render(&mesh, camera, part, w, h, quick, frame);
            if part == Part::Gpu && !exploded {
                let pins = if quick { gpu.pcb_pins } else { gpu.gpu_pins };
                assert!(pins.iter().all(Option::is_some));
                assert_eq!(gpu.gpu_pins, cpu.gpu_pins);
                assert_eq!(gpu.pcb_pins, cpu.pcb_pins);
            }
            assert_eq!(gpu.board_tags, cpu.board_tags);
            assert_eq!(gpu.board_pins, cpu.board_pins);
            assert_eq!(gpu.cpu_pins, cpu.cpu_pins);
            if part == Part::Cpu && !exploded {
                assert_eq!(
                    gpu.cpu_pins.iter().flatten().count(),
                    if quick { 1 } else { 4 }
                );
            }
            if part == Part::Storage {
                assert_eq!(gpu.board_tags.len(), if quick { 1 } else { 5 });
            }
            if part == Part::Memory {
                assert!(gpu.board_pins.iter().all(Option::is_some));
                assert_eq!(gpu.board_tags.len(), 5);
            }
            let hits = gpu.ids.iter().zip(&cpu.ids).filter(|(a, b)| a == b).count();
            let error: u64 = gpu
                .pixels
                .iter()
                .zip(&cpu.pixels)
                .map(|(a, b)| {
                    [0, 8, 16]
                        .into_iter()
                        .map(|n| u64::from(((a >> n) & 255u32).abs_diff((b >> n) & 255u32)))
                        .sum::<u64>()
                })
                .sum();
            let mae = error as f64 / (w * h * 3) as f64;
            println!(
                "{angle:?} exploded={exploded} quick={quick} hits={hits}/{} color MAE={mae:.2}",
                w * h
            );
            assert!(hits > w * h * 99 / 100);
            assert!(mae < 7.);
            if camera == Camera::default() {
                assert!(!gpu.spots.is_empty());
                let original = gpu.pixels.clone();
                gpu.update(Some([44, 36, 2, 1105]), false);
                assert_ne!(original, gpu.pixels);
                gpu.update(None, false);
                assert_eq!(original, gpu.pixels);
            }
        }
        for gpu in [true, false] {
            let count = if gpu { 60 } else { 12 };
            let start = Instant::now();
            for i in 0..count {
                let cam = Camera {
                    yaw: 0.4 + (i % 12) as f32 * 0.05,
                    ..Default::default()
                };
                let img = if gpu {
                    renderer.render(cam, Part::Empty, w, h, true, Default::default())?
                } else {
                    super::super::render(&mesh, cam, Part::Empty, w, h, true, Default::default())
                };
                std::hint::black_box(img);
            }
            println!(
                "960x632 orbit, GPU={gpu}, {} frames, {:.2} ms/frame incl. readback, no GDI",
                count,
                start.elapsed().as_secs_f64() * 1000. / count as f64
            );
        }
        for (w, h) in [(1200, 790), (1440, 948), (1920, 1264), (697, 459)] {
            let img = renderer.render(
                Camera::default(),
                Part::Empty,
                w,
                h,
                false,
                Default::default(),
            )?;
            assert_eq!(img.ids.len(), w * h);
            assert!(!img.spots.is_empty());
            assert!(!img.base_edge.is_empty());
        }
        drop(renderer);
        assert!(adapter.trim());
        let mut view = crate::ui::twin::View::new(true);
        assert!(view.cache.borrow().device.is_none());
        let mut first = None;
        for _ in 0..8 {
            view.draw(w, h, None, None, |img| {
                assert_eq!(img.pick(430, 537, false), Part::Display);
            });
            assert!(view.using_gpu());
            view.suspend();
            let cache = view.cache.borrow();
            assert!(cache.renderer.is_none() && cache.mesh.is_none());
            assert!(cache.image.pixels.is_empty());
            let device = &cache.device.as_ref().unwrap().0;
            assert_eq!(device, first.get_or_insert_with(|| device.clone()));
        }
        Ok(())
    }
}

#[cfg(test)]
mod studio;
