//! Hardware Direct3D 11 scene. The native window composites GDI labels over a
//! cached DIB. Blade angles and temperature colors update the constant buffer.
use super::{
    super::RenderKey,
    region::{Rect, Sweep},
};
use super::{Camera, DIST, HEIGHT, Image, Mesh, Part, Projection, V, WIDTH, finish, live};
use ch270::chassis::{ROOF_PANEL, ROOF_WIRE, ROTORS, Rotor, SIDE_PANEL, SIDE_WIRE, ZONES};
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
    color: ID3D11RenderTargetView,
    depth: ID3D11DepthStencilView,
    inputs: [Option<ID3D11ShaderResourceView>; 2],
    output: ID3D11Texture2D,
    resolved: ID3D11RenderTargetView,
    staging: ID3D11Texture2D,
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
    fn new(device: &ID3D11Device, width: usize, height: usize) -> Result<Self> {
        let ss = samples(width, height);
        match Self::allocate(device, width, height, ss) {
            Err(_) if ss > 1 => Self::allocate(device, width, height, 1),
            result => result,
        }
    }

    fn allocate(device: &ID3D11Device, width: usize, height: usize, ss: usize) -> Result<Self> {
        let full = D3D11_TEXTURE2D_DESC {
            Width: (width * ss) as u32,
            Height: (height * ss) as u32,
            MipLevels: 1,
            ArraySize: 1,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            ..Default::default()
        };
        let single = D3D11_TEXTURE2D_DESC {
            Width: width as u32,
            Height: height as u32,
            Format: DXGI_FORMAT_R32_UINT,
            ..full
        };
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
        let output = texture(D3D11_TEXTURE2D_DESC {
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            ..single
        })?;
        let staging = texture(D3D11_TEXTURE2D_DESC {
            Usage: D3D11_USAGE_STAGING,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            ..single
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
                resolved: create(|o| device.CreateRenderTargetView(&output, None, Some(o)))?,
                output,
                staging,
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

pub(in crate::ui::twin) struct Renderer {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    layout: ID3D11InputLayout,
    vertices: ID3D11Buffer,
    indices: ID3D11Buffer,
    opaque: u32,
    rotors: Vec<Rotor>,
    sweeps: Vec<Sweep>,
    fan_layout: ch270::model::FanLayout,
    glass: Vec<(u32, [V; 3], Part)>,
    uniforms: ID3D11Buffer,
    geometry: ID3D11VertexShader,
    screen: ID3D11VertexShader,
    studio: ID3D11PixelShader,
    surface: ID3D11PixelShader,
    resolve: ID3D11PixelShader,
    blend: ID3D11BlendState,
    write: ID3D11DepthStencilState,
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
        let mut data = Vec::with_capacity(scene.faces.len() * 3);
        let mut glass = Vec::new();
        let mut opaque = 0;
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
        let buffer =
            |bytes: usize, bind: D3D11_BIND_FLAG, initial: Option<D3D11_SUBRESOURCE_DATA>| unsafe {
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
                create(|o| {
                    device.CreateBuffer(&desc, initial.as_ref().map(std::ptr::from_ref), Some(o))
                })
            };
        let vertices = buffer(
            size_of_val(data.as_slice()),
            D3D11_BIND_VERTEX_BUFFER,
            Some(D3D11_SUBRESOURCE_DATA {
                pSysMem: data.as_ptr().cast(),
                ..Default::default()
            }),
        )?;
        let indices = buffer(
            glass.len().max(1) * size_of::<[u32; 3]>(),
            D3D11_BIND_INDEX_BUFFER,
            None,
        )?;
        let uniforms = buffer(size_of::<Uniforms>(), D3D11_BIND_CONSTANT_BUFFER, None)?;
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
        let depth = |mask| unsafe {
            let desc = D3D11_DEPTH_STENCIL_DESC {
                DepthEnable: true.into(),
                DepthFunc: D3D11_COMPARISON_GREATER,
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
                MaxAnisotropy: 1,
                ..Default::default()
            };
            let linear = create(|o| device.CreateSamplerState(&sampler, Some(o)))?;
            context.VSSetShaderResources(2, Some(&[Some(srv)]));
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
                write: depth(D3D11_DEPTH_WRITE_MASK_ALL)?,
                test: depth(D3D11_DEPTH_WRITE_MASK_ZERO)?,
                vertices,
                indices,
                opaque,
                rotors: scene.rotors.clone(),
                sweeps: Sweep::collect(scene),
                fan_layout: scene.layout,
                glass,
                uniforms,
                device,
                context,
                targets: None,
            })
        }
    }

    fn glass_order(&self, proj: &Projection) -> Vec<[u32; 3]> {
        let mut order: Vec<_> = self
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
                camera: cam,
                selected: focus,
                width,
                height,
                quick,
                spinning: false,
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
        let resized = self.targets.as_ref().map(|t| t.size) != Some((width, height));
        if resized {
            self.targets = None;
            self.targets = Some(Targets::new(&self.device, width, height)?);
        }
        let t = self
            .targets
            .as_ref()
            .ok_or_else(|| Error::from_hresult(E_FAIL))?;
        let ss = t.ss;
        let (w, h) = (width * ss, height * ss);
        let proj = Projection::new(cam, w, h);
        let full = Rect::full(width, height);
        let dirty = if !resized && (image.width, image.height) == (width, height) {
            Sweep::changed(&self.sweeps, last, key, &proj, ss)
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
                axis(proj.right),
                axis(proj.up),
                [
                    proj.eye.0,
                    proj.eye.1,
                    proj.eye.2,
                    proj.clearance + proj.pcb + proj.package,
                ],
            ],
            projection: [proj.width, proj.height, proj.scale, DIST],
            canvas: [w as f32, h as f32, ss as f32, focus as u8 as f32],
            mode: [
                proj.perspective,
                proj.spread.max(proj.clearance),
                super::lens(cam).floor,
                0.,
            ],
            viewport: [WIDTH as f32, HEIGHT as f32, cam.zoom, proj.emphasis],
            shifts: PARTS.map(|p| {
                let V(x, y, z) = proj.offset(p);
                [x, y, z, proj.hidden(p) as u8 as f32]
            }),
            spins: frame.spins(&self.rotors),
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
                Some(&Some(self.vertices.clone())),
                Some(&(size_of::<Vertex>() as u32)),
                Some(&0),
            );
            ctx.VSSetShader(&self.geometry, None);
            ctx.PSSetShader(&self.surface, None);
            ctx.Draw(self.opaque, 0);

            if !indices.is_empty() {
                ctx.UpdateSubresource(&self.indices, 0, None, indices.as_ptr().cast(), 0, 0);
                ctx.IASetIndexBuffer(&self.indices, DXGI_FORMAT_R32_UINT, 0);
                ctx.OMSetDepthStencilState(&self.test, 0);
                ctx.OMSetBlendState(&self.blend, None, u32::MAX);
                ctx.DrawIndexed(indices.len() as u32 * 3, 0, 0);
                ctx.OMSetBlendState(None, None, u32::MAX);
            }

            ctx.RSSetViewports(Some(&[viewport(width, height)]));
            ctx.RSSetScissorRects(Some(&[rect(dirty, 1)]));
            ctx.OMSetRenderTargets(Some(&[Some(t.resolved.clone())]), None);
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
                &t.staging,
                0,
                area.left,
                area.top,
                0,
                &t.output,
                0,
                Some(&area),
            );

            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            ctx.Map(&t.staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            // RowPitch may include padding between rows. Use only the valid
            // texels of each row, never the padding at the end of a texture.
            let stride = mapped.RowPitch as usize;
            if mapped.pData.is_null() || stride < width * 4 {
                ctx.Unmap(&t.staging, 0);
                return Err(Error::from_hresult(E_FAIL));
            }
            // A staging texture retains the last complete frame outside the
            // copied rectangle. Never assume RowPitch is exactly width * 4.
            let sample = |x: usize, y: usize| {
                mapped
                    .pData
                    .byte_add(y * stride + x * 4)
                    .cast::<u32>()
                    .read_unaligned()
            };
            let mut rebuild = dirty == full;
            if !rebuild {
                // With a fixed camera the digit/outline masks are invariant
                // unless a blade actually covers or uncovers a display pixel.
                'rows: for y in dirty.y0..dirty.y1 {
                    for x in dirty.x0..dirty.x1 {
                        let word = sample(x, y);
                        let part = PARTS[((word >> 24) & 15) as usize];
                        let i = y * width + x;
                        if (image.ids[i] == Part::Display) != (part == Part::Display) {
                            rebuild = true;
                            break 'rows;
                        }
                        image.ids[i] = part;
                        image.visible |= 1u16 << (part as u8);
                        image.pixels[i] = word & 0xffffff;
                    }
                }
            }
            if rebuild {
                // Intersect a marked pixel ray with the front LED plane only.
                // The renderer needs no CPU depth buffer for any other pixel.
                let plane = 111.8 + proj.offset(Part::Display).2;
                let denominator = proj.eye.2 * DIST - proj.perspective * plane;
                *image = finish(
                    std::mem::take(image),
                    key,
                    self.fan_layout,
                    ss,
                    &proj,
                    |x, y| {
                        let word = sample(x, y);
                        let part = PARTS[((word >> 24) & 15) as usize];
                        let depth = if word & (16 << 24) != 0 && denominator.abs() > 0.0001 {
                            let u = (x as f32 * ss as f32 + 0.5 - proj.width) / proj.scale;
                            let v = (proj.height - y as f32 * ss as f32 - 0.5) / proj.scale;
                            1. + (plane - proj.right.2 * u - proj.up.2 * v) / denominator
                        } else {
                            f32::NAN
                        };
                        (word & 0xffffff, part, depth)
                    },
                );
            } else {
                // The prior image may already contain lit digits. Read mask
                // base colours from the clean resolved texture, not image.pixels.
                let restore = |i: usize, base: &mut u32| {
                    let (x, y) = (i % width, i / width);
                    if (dirty.x0..dirty.x1).contains(&x) && (dirty.y0..dirty.y1).contains(&y) {
                        *base = sample(x, y) & 0xffffff;
                    }
                };
                for s in &mut image.spots {
                    restore(s.pixel, &mut s.base);
                }
                for (i, c) in &mut image.base_edge {
                    restore(*i, c);
                }
                image.locate_labels(&proj, ss);
            }
            ctx.Unmap(&t.staging, 0);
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
            let mut key = RenderKey {
                camera,
                selected: Part::Empty,
                width,
                height,
                quick: false,
                spinning: true,
                frame: Default::default(),
            };
            let mut image = Image::default();
            renderer.draw(key, None, &mut image)?;
            image.update(Some([38, 34, 7, 1030]), true);
            for i in 0..4 {
                let last = key;
                match i {
                    0 => {
                        key.frame.phases[0] = 0.28;
                        key.frame.phases[ROTORS - 1] = 0.52;
                    }
                    1 => key.frame.phases[4] = 1.3,
                    2 => key.frame.phases.fill(2.14),
                    _ => key.frame.tints[0] = Some(0xf8a529),
                }
                if width == 1200 && i == 0 {
                    let ss = renderer.targets.as_ref().unwrap().ss;
                    let proj = Projection::new(camera, width * ss, height * ss);
                    let r = Sweep::changed(&renderer.sweeps, Some(last), key, &proj, ss);
                    area = (r.x1 - r.x0) * (r.y1 - r.y0);
                    assert!(area > 0 && area < width * height / 4);
                }
                renderer.draw(key, Some(last), &mut image)?;
                let mut reference =
                    renderer.render(camera, Part::Empty, width, height, false, key.frame)?;
                let digits = (i % 2 == 0).then_some([44, 39, 2, 1105]);
                image.update(digits, i % 2 != 0);
                reference.update(digits, i % 2 != 0);
                assert_eq!(image.anchors, reference.anchors);
                assert!(
                    image.ids == reference.ids,
                    "{width} / {angle:?} / {i}: different picking surfaces"
                );
                let mismatch = image
                    .pixels
                    .iter()
                    .zip(&reference.pixels)
                    .filter(|(a, b)| a != b)
                    .count();
                assert_eq!(mismatch, 0, "{width} / {angle:?} / {i}: stale pixels");
            }
        }
        println!("Fan-only transfer: {} bytes at 1200x790", area * 4);
        Ok(())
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
            (Angle::Top, false, false, Part::Psu),
            (Angle::Left, false, false, Part::Side),
            (Angle::Orbit, false, true, Part::Empty),
            (Angle::Orbit, false, false, Part::Cpu),
            (Angle::Orbit, false, true, Part::Cpu),
            (Angle::Orbit, true, false, Part::Cpu),
            (Angle::Orbit, false, false, Part::Board),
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
                Part::Board | Part::Storage | Part::Gpu | Part::Cpu | Part::Bottom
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
            if part == Part::Gpu && !exploded && !quick {
                assert!(gpu.pcb_pins.iter().all(Option::is_some));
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
