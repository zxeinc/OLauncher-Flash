use crate::theme::{colors, lerp};
use eframe::egui::{self, Color32, TextureOptions, Ui};
use std::time::Duration;

const SCENE_FPS: f64 = 24.0;

#[derive(Clone, Copy, Default)]
struct SceneClock {
    elapsed: f64,
    last: Option<f64>,
}

impl SceneClock {
    fn tick(&mut self, now: f64, active: bool) -> (u64, Option<Duration>) {
        if active {
            if let Some(last) = self.last.replace(now) {
                self.elapsed += (now - last).clamp(0., 0.15);
            }
        } else {
            self.last = None;
        }
        // Schedule the next frame boundary, even after early input or a late repaint.
        let position = self.elapsed * SCENE_FPS;
        let delay = active.then(|| Duration::from_secs_f64((1. - position.fract()) / SCENE_FPS));
        (position.floor() as u64, delay)
    }
}

pub fn show(ui: &mut Ui, animate: bool) {
    let height = (ui.ctx().screen_rect().height() * 0.37).clamp(164.0, 260.0);
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height),
        egui::Sense::hover(),
    );
    if !ui.is_rect_visible(rect) {
        return;
    }

    let active =
        animate && ui.input(|input| input.focused && input.viewport().minimized != Some(true));
    let id = ui.id().with(("scene-time", colors().id));
    let now = ui.input(|input| input.time);
    let (frame, delay) = ui.data_mut(|data| {
        data.get_temp_mut_or_default::<SceneClock>(id)
            .tick(now, active)
    });
    if let Some(delay) = delay {
        ui.ctx().request_repaint_after(delay);
    }

    let size = [
        ((rect.width() / height * 144.).round() as usize).clamp(1, 1024),
        144,
    ];
    // Keep an uploaded frame across input events, including when motion is off.
    let key = ui.id().with("voxel-frame");
    type Cached = (u64, [usize; 2], String, egui::TextureHandle);
    let mut cached = ui.data(|d| d.get_temp::<Cached>(key));
    let name = colors().id;
    if cached
        .as_ref()
        .is_none_or(|(f, s, n, _)| *f != frame || *s != size || n != name)
    {
        let image = render(name, size, (frame as f64 / SCENE_FPS) as f32);
        let texture = if let Some((_, _, _, mut tex)) = cached.take() {
            tex.set(image, TextureOptions::NEAREST);
            tex
        } else {
            ui.ctx()
                .load_texture("voxel", image, TextureOptions::NEAREST)
        };
        cached = Some((frame, size, name.into(), texture));
        ui.data_mut(|d| d.insert_temp(key, cached.clone().unwrap()));
    }
    if let Some((_, _, _, tex)) = cached {
        ui.put(
            rect,
            egui::Image::new((tex.id(), rect.size())).corner_radius(12.),
        );
    }
}

type V = [f32; 3];
const SNOW: u32 = 0xf5fbff;
const WOOD: u32 = 0x985737;
const INK: u32 = 0x292039;
const GOLD: u32 = 0xffc448;
fn rgb(n: u32) -> Color32 {
    Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8)
}
struct World {
    img: egui::ColorImage,
    depth: Vec<f32>,
    yaw: (f32, f32),
    pitch: (f32, f32),
}
impl World {
    fn project(&self, [x, y, z]: V) -> V {
        let (s, c) = self.yaw;
        let (a, b) = self.pitch;
        let d = z * c - x * s;
        [
            self.img.size[0] as f32 * 0.5 + 12. * (x * c + z * s),
            72. + 12. * (d * a - y * b),
            d * b + y * a,
        ]
    }
    // Orthographic projection keeps faces parallel. Invert their two screen
    // axes per pixel and interpolate depth, including overlapping thin parts.
    fn face(&mut self, p: V, u: V, v: V, color: impl Fn(f32, f32) -> Color32) {
        let det = u[0] * v[1] - u[1] * v[0];
        if det.abs() < 0.001 {
            return;
        }
        let [w, h] = self.img.size;
        let bounds = |i: usize, n: usize| {
            let extent = (u[i].abs() + v[i].abs()) * 0.5;
            ((p[i] - extent).ceil() as usize)..((p[i] + extent).floor() as usize + 1).min(n)
        };
        for y in bounds(1, h) {
            for x in bounds(0, w) {
                let dx = x as f32 - p[0];
                let dy = y as f32 - p[1];
                let a = (dx * v[1] - dy * v[0]) / det;
                let b = (dy * u[0] - dx * u[1]) / det;
                if a.abs().max(b.abs()) > 0.50001 {
                    continue;
                }
                let z = p[2] + a * u[2] + b * v[2];
                let k = y * w + x;
                if z > self.depth[k] {
                    self.depth[k] = z;
                    self.img.pixels[k] = color(a, b);
                }
            }
        }
    }
    fn block(&mut self, pos: V, size: V, col: u32) {
        self.capped(pos, size, 0., col, col);
    }
    // One depth surface for both materials prevents z-fighting and raster seams.
    fn capped(&mut self, pos: V, size: V, cap: f32, col: u32, top: u32) {
        let split = 0.5 - cap / size[1];
        let p = self.project(pos);
        let axes: [V; 3] = std::array::from_fn(|i| {
            let mut end = pos;
            end[i] += size[i];
            let q = self.project(end);
            std::array::from_fn(|j| q[j] - p[j])
        });
        let base = rgb(col);
        for i in 0..3 {
            let sign = axes[i][2].signum();
            let center = std::array::from_fn(|j| p[j] + axes[i][j] * sign * 0.5);
            let shade = match i {
                0 => 0.32,
                1 => 0.,
                _ => 0.12,
            };
            let bottom = lerp(base, rgb(0x171333), shade);
            let upper = lerp(rgb(top), rgb(0x171333), shade);
            self.face(center, axes[(i + 1) % 3], axes[(i + 2) % 3], |a, b| {
                let height = match i {
                    0 => a,
                    1 => sign * 0.5,
                    _ => b,
                };
                if height >= split {
                    upper
                } else {
                    bottom
                }
            });
        }
    }
    fn cube(&mut self, p: V, s: f32, c: u32) {
        self.block(p, [s; 3], c)
    }
    fn island(&mut self, top: u32, rock: u32) {
        for i in -4i32..=4 {
            for j in -3i32..=3 {
                let r = i * i + j * j;
                if r > 18 {
                    continue;
                }
                let x = i as f32;
                let z = j as f32;
                let n = (i * 17 + j * 31).rem_euclid(5);
                let h = 0.5 + (18 - r) as f32 * 0.085 + n as f32 * 0.14;
                self.capped(
                    [x, -2.18 - h * 0.5, z],
                    [1., h + 0.38, 1.],
                    0.38,
                    if n == 0 { rock + 0x090604 } else { rock },
                    if n == 1 { top - 0x070402 } else { top },
                );
            }
        }
    }
    fn pine(&mut self, x: f32, z: f32, k: f32) {
        self.block([x, -2. + k, z], [0.5, 2. * k, 0.5], WOOD);
        for i in 0..4 {
            let y = -2. + (1.3 + i as f32 * 0.87) * k;
            let d = (3. - i as f32 * 0.63) * k;
            self.capped(
                [x, y + 0.08 * k, z],
                [d, 0.87 * k, d],
                0.25 * k,
                0x27726b,
                SNOW,
            );
        }
    }
}

fn render(name: &str, size: [usize; 2], t: f32) -> egui::ColorImage {
    let (sky, horizon, sun) = match name {
        "dark" => (0x090c20, 0x382956, 0xb7bdff),
        "sakura" => (0xfa9fc3, 0xffebce, 0xfffbcf),
        "night-sakura" => (0x241439, 0xac467f, 0xffdcaf),
        "pearl" => (0x449fd4, 0xc6faff, 0xfffcd3),
        "peach" => (0xfa8267, 0xffdea6, 0xfff2c5),
        "matcha" => (0x54bda7, 0xedffa8, 0xfffbcc),
        "lilac" => (0x8870df, 0xffd5ec, 0xffefcc),
        "glacier" => (0x104579, 0x57ecda, 0xcdfaff),
        "amethyst" => (0x231244, 0x8739c1, 0xdedaff),
        "forest" => (0x092e39, 0x43966f, 0xffea81),
        "graphite" => (0x242739, 0x907b85, 0xffb76b),
        _ => (0x467cce, 0xc7efff, 0xfff6cf),
    };
    let mut img = egui::ColorImage::new(size, Color32::BLACK);
    let w = size[0];
    for (i, line) in img.pixels.chunks_mut(w).enumerate() {
        line.fill(lerp(rgb(sky), rgb(horizon), (i as f32 / 118.).min(1.)));
    }
    let space = matches!(name, "dark" | "amethyst");
    if !space {
        for (layer, shade) in [0.24, 0.45, 0.62].into_iter().enumerate() {
            let l = layer as f32;
            for x in 0..w {
                let u = (x / 4) as f32 * 0.22 + l * 5. + (t * 0.18).sin() * 0.22;
                let y = if matches!(name, "glacier" | "pearl" | "matcha") && layer > 0 {
                    83. + l * 10.
                } else {
                    84. + l * 19. + u.sin() * 12. + (u * 2.7).sin() * 4.
                };
                for j in y as usize..144 {
                    img.pixels[j * w + x] = lerp(rgb(horizon), rgb(sky), shade);
                }
            }
        }
        let cx = w * 3 / 4;
        for y in 21..43 {
            for x in cx.saturating_sub(11)..(cx + 11).min(w) {
                img.pixels[y * w + x] = rgb(sun);
            }
        }
    }
    if matches!(name, "pearl" | "matcha" | "glacier") {
        for i in 0..48 {
            let x = (i * 127 + i * i * 31) as f32 - t * 6.;
            let y = 96 + (i * 17 + i * i * 3) % 47;
            for k in 0..(5 + i % 19) {
                let j = y * w + (x.rem_euclid(w as f32) as usize + k) % w;
                img.pixels[j] = lerp(img.pixels[j], rgb(SNOW), 0.23);
            }
        }
    }
    for i in 0..if space { 110 } else { 12 } {
        let x = (((i * 137 + i * i * 57) % 10007) as f32 + t * if space { 0. } else { 3. })
            % (w as f32 + 60.)
            - 50.;
        let y = 8 + (i * 53 + i * i * 7) % if space { 132 } else { 59 };
        let alpha = if space {
            0.65 + 0.32 * (t * 2. + i as f32).sin()
        } else {
            0.28
        };
        for j in y..y + if space { 2 } else { 5 } {
            for k in (x as usize)
                ..((x + if space { 2. } else { 22. + (i % 4) as f32 * 8. }) as usize).min(w)
            {
                let c = &mut img.pixels[j * w + k];
                *c = lerp(*c, rgb(SNOW), alpha);
            }
        }
    }
    let mut m = World {
        img,
        depth: vec![f32::NEG_INFINITY; w * 144],
        yaw: (-0.48 + 0.31 * (t * 0.42).sin()).sin_cos(),
        pitch: (0.36 + 0.045 * (t * 0.5).sin()).sin_cos(),
    };
    let bob = (t * 1.6).sin() * 0.4;
    match name {
        "winter" => {
            m.island(SNOW, 0x617b97);
            m.pine(-3., -1., 1.24);
            m.pine(3., -2., 0.87);
            m.pine(-3., 2., 0.72);
            for i in 0..5 {
                m.block(
                    [0., -1.7 + i as f32 * 0.6, 0.],
                    [4.2, 0.6, 3.4],
                    if i % 2 == 0 { WOOD } else { 0xb87545 },
                );
            }
            for i in 0..4 {
                let d = 5.6 - i as f32 * 1.35;
                let y = 1. + i as f32 * 0.65;
                m.capped([0., y + 0.05, 0.], [d, 0.65, 4.2], 0.26, 0x592f43, SNOW);
            }
            m.block([0., -0.86, 1.75], [0.92, 2.25, 0.18], 0x602f2f);
            m.cube([0.3, -1., 1.87], 0.16, GOLD);
            for x in [-1.33, 1.33] {
                for i in [-0.24, 0.24] {
                    for j in [-0.24, 0.24] {
                        m.cube(
                            [x + i, -0.43 + j, 1.71],
                            0.4,
                            if bob > 0.25 { 0xffe486 } else { GOLD },
                        );
                    }
                }
            }
            m.block([1.54, 2.46, -0.87], [0.8, 2.22, 0.8], 0x914051);
            for i in 0..5 {
                let a = (t * 0.55 + i as f32 * 0.2).fract();
                m.cube(
                    [1.54 + a * a * 2., 3.7 + a * 2.7, -0.87],
                    0.38 + a * 0.46,
                    0xd1e4fe,
                );
            }
            for i in 0..86 {
                let a = i as f32;
                m.cube(
                    [
                        ((a * 17.73) % 36.) - 18. + (t + a).sin(),
                        6. - (t * (1. + a % 3.) + a * 7.1) % 13.,
                        a * 5.31 % 12. - 6.,
                    ],
                    0.09 + a % 3. * 0.038,
                    SNOW,
                );
            }
        }
        "sakura" => {
            m.island(0x9aca79, 0x93615b);
            m.block([-1., 0., 0.], [1., 4., 1.], 0x673849);
            for (x, y, z) in [
                (-3., 1., 0.),
                (1., 1.5, -1.),
                (-0.7, 3., 0.),
                (-1., 1.6, 1.5),
            ] {
                m.block([(x - 1.) / 2., y - 0.9, z / 2.], [2.5, 0.6, 1.6], WOOD);
                m.block([x, y, z], [3.1, 1.7, 2.6], 0xf47ca6);
                m.block([x, y + 0.86, z], [2.3, 0.72, 2.3], 0xffb7d1);
            }
            for x in [1.3, 3.4] {
                m.block([x, -0.5, 1.2], [0.32, 3., 0.34], 0xc32a42);
            }
            for y in [0.5, 1.2] {
                m.block(
                    [2.35, y, 1.2],
                    [3.5, 0.29, 0.49],
                    if y > 1. { INK } else { 0xec4654 },
                );
            }
            for i in 0..36 {
                let a = i as f32;
                let h = (a * 3.47 + t * 1.1) % 7.;
                m.block(
                    [
                        a * 7.34 % 10. - 6. + h * 0.55 + (a + t).cos(),
                        4. - h,
                        a % 6. - 2.,
                    ],
                    [0.22, 0.13, 0.2],
                    0xffdaee,
                );
            }
        }
        "dark" => {
            m.yaw = (t * 0.29).sin_cos();
            for x in -2..=2 {
                for y in -2..=2 {
                    for z in -2..=2 {
                        if (5..=8).contains(&(x * x + y * y + z * z)) {
                            m.cube(
                                [x as f32, y as f32, z as f32],
                                1.,
                                [0x917bee, 0x5744ae, 0xc0adff, 0x7256ce, 0x483a92]
                                    [(y + 2) as usize],
                            );
                        }
                    }
                }
            }
            for i in 0..76 {
                let a = i as f32 * 0.083 + t * 0.25;
                m.cube(
                    [5. * a.cos(), 1.42 * a.sin(), 5. * a.sin()],
                    0.32,
                    if i % 5 == 0 { SNOW } else { 0x85e2ff },
                );
            }
            let a = t * 0.84;
            m.cube([6. * a.cos(), -2.7 * a.sin(), 6. * a.sin()], 1.2, 0xffcb76);
        }
        "pearl" => {
            for i in 0..3 {
                m.block(
                    [0., bob - 2.6 + i as f32 * 0.6, 0.],
                    [5. + i as f32 * 1.6, 0.65, 2. + i as f32 * 0.52],
                    if i == 1 { WOOD } else { 0x643748 },
                );
            }
            m.block([0., bob + 1., 0.], [0.27, 6.2, 0.27], WOOD);
            for i in 0..7 {
                let k = i as f32;
                m.block(
                    [
                        -1.9 + k * 0.16,
                        bob - 0.65 + k * 0.61,
                        (0.5 * k).sin() * (0.6 + bob),
                    ],
                    [3.3 - k * 0.38, 0.65, 0.38],
                    SNOW,
                );
                m.block(
                    [1.8 - k * 0.16, bob - 0.65 + k * 0.61, 0.],
                    [3. - k * 0.4, 0.63, 0.34],
                    if i % 3 == 0 { 0xf04b50 } else { 0xffeac3 },
                );
            }
            m.block([0.89, 4. + bob, bob], [1.8, 0.67, 0.33], 0xe84247);
            for i in 0..32 {
                let k = i as f32;
                m.block(
                    [
                        10. - (k * 5.7 + t * 3.) % 20.,
                        -3. + 0.26 * (k + t * 3.).sin(),
                        k % 7. - 3.,
                    ],
                    [1.3, 0.2, 0.38],
                    0xa8faff,
                );
            }
        }
        "lilac" => {
            m.island(0xafa0ee, 0x745698);
            for i in 0..4 {
                let d = 3.6 - i as f32 * 0.38;
                m.block([0., i as f32 - 1.5, 0.], [d, 1., d], 0xffecc9);
            }
            for i in 0..3 {
                let d = 3.6 - i as f32;
                m.block([0., i as f32 * 0.65 + 2.25, 0.], [d, 0.69, d], 0x6a4786);
            }
            m.block([0., -1., 1.8], [1., 2., 0.35], WOOD);
            m.cube([0., 1.8, 2.25], 0.75, GOLD);
            for i in 0..4 {
                let (s, c) = (t * 0.85 + i as f32 * std::f32::consts::FRAC_PI_2).sin_cos();
                for j in 1..=8 {
                    let r = j as f32 * 0.47;
                    m.cube([c * r, 1.8 + s * r, 2.32], 0.49, WOOD);
                    if j > 3 {
                        m.cube([c * r - s * 0.5, 1.8 + s * r + c * 0.5, 2.32], 0.52, SNOW);
                    }
                }
            }
        }
        "matcha" => {
            let hop = (t * 2.).sin().max(0.);
            for i in -3..=3 {
                let d = if i == 0 { 4. } else { 8. - (i as f32).abs() };
                m.block(
                    [i as f32, -2.3, if i == 0 { -1.8 } else { 0. }],
                    [1., 0.42, d],
                    0x428e44,
                );
            }
            let y = hop * 3. - 1.;
            m.block([0., y, 0.], [4., 2., 3.], 0x86d548);
            m.block([0., y - 0.48, 1.51], [3.4, 0.86, 0.2], 0xffedaf);
            for x in [-1.35, 1.35] {
                m.cube([x, y + 1.23, 0.85], 1.38, 0x9feb54);
                m.block(
                    [x, y + 1.25, 1.6],
                    [0.85, if t % 4. > 3.78 { 0.12 } else { 0.92 }, 0.22],
                    INK,
                );
                m.cube([x - 0.18, y + 1.42, 1.74], 0.2, SNOW);
                m.block(
                    [x * 1.56, y - 0.65 - hop * 0.6, 0.],
                    [1.2, 0.8, 2.],
                    0x54a84a,
                );
                m.block([x, y + 0.24, 1.58], [0.61, 0.24, 0.16], 0xff936f);
            }
            m.block([0., y + 0.21, 1.58], [1.54, 0.14, 0.15], INK);
            for i in 0..12 {
                let a = i as f32 * 0.524;
                m.cube([a.sin() * 4.4, -2. + hop, a.cos() * 4.4], 0.28, 0xaeffff);
            }
        }
        "peach" => {
            for i in 0..6 {
                let d = [2., 4., 5., 5., 4., 2.][i];
                for j in 0..d as i32 {
                    m.block(
                        [j as f32 - d / 2. + 0.5, bob + i as f32 * 0.84 - 0.6, 0.],
                        [1., 0.86, d],
                        if (j as f32 - d / 2.).rem_euclid(2.) == 0. {
                            0xff6751
                        } else {
                            0xffefb4
                        },
                    );
                }
            }
            for x in [-0.84, 0.84] {
                for z in [-0.84, 0.84] {
                    m.block([x, bob - 2., z], [0.13, 2., 0.13], INK);
                }
            }
            m.block([0., bob - 3.45, 0.], [2., 1.27, 2.], WOOD);
            m.block([0., bob - 2.88, 0.], [2.22, 0.32, 2.22], GOLD);
            m.cube([0., bob - 1.68, 0.], 0.45 + 0.15 * (t * 9.).sin(), GOLD);
            for i in 0..6 {
                let a = i as f32;
                let x = 15. - (a * 7.7 + t * 1.4) % 30.;
                m.block([x, a % 4. - 3., -4.], [4., 0.72, 1.8], SNOW);
                m.cube([x, a % 4. - 2.6, -4.], 1.42, SNOW);
            }
        }
        "night-sakura" => {
            m.island(0xde739b, 0x523559);
            for i in 0..3 {
                let d = 4. - i as f32;
                let y = i as f32 * 1.95 - 1.3;
                m.block([0., y, 0.], [d, 1.42, d], 0xba294d);
                for x in [-0.32, 0., 0.32] {
                    m.block([x * d, y, d / 2.], [d * 0.18, 0.84, 0.16], 0xffb358);
                }
                m.block([0., y + 0.89, 0.], [d + 1.6, 0.48, d + 1.6], INK);
                for x in [-1., 1.] {
                    for z in [-1., 1.] {
                        m.cube(
                            [x * (d / 2. + 0.58), y + 1.18, z * (d / 2. + 0.58)],
                            0.48,
                            INK,
                        );
                    }
                }
            }
            m.block([0., 4., 0.], [0.2, 1.45, 0.2], GOLD);
            for i in 0..13 {
                let a = i as f32;
                let y = (a * 7.7 + t * 0.93) % 12. - 6.;
                let x = (4. + a % 6.) * if i % 2 == 0 { 1. } else { -1. } + (t + a).sin();
                m.block([x, y, a % 4.], [0.62, 0.86, 0.62], 0xff8844);
                m.cube([x, y - 0.44, a % 4.], 0.44, GOLD);
            }
        }
        "glacier" => {
            for i in -2..=2 {
                let a = i as f32;
                let d = if i == 0 { 6. } else { 3. };
                let y = -2.5 + (a + t * 1.6).sin() * 0.4;
                m.capped([a * 5., y + 0.085, 0.], [d, 1.42, d], 0.29, 0x57cde4, SNOW);
            }
            m.block([0., bob, 0.], [3.3, 3., 2.8], INK);
            m.block([0., bob, 1.4], [2.5, 2.52, 0.43], SNOW);
            m.cube([0., bob + 2.18, 0.], 3., INK);
            for x in [-1., 1.] {
                m.block([x * 0.77, bob + 2., 1.5], [1.23, 1.95, 0.2], SNOW);
                m.cube([x * 0.83, bob + 2.36, 1.57], 0.46, INK);
                m.block([x, bob - 1.4, 1.], [1.12, 0.48, 2.25], GOLD);
                for i in 0..4 {
                    let a = i as f32 * 0.49;
                    let (s, c) = (0.8 + 0.72 * (t * 4.).sin()).sin_cos();
                    m.block(
                        [x * (1.8 + a * s), bob + 0.87 - a * c, 0.],
                        [0.62, 0.75, 1.2],
                        INK,
                    );
                }
            }
            m.block([0., bob + 1.8, 1.81], [0.84, 0.41, 0.73], GOLD);
        }
        "amethyst" => {
            m.yaw = (t * 0.6).sin_cos();
            for i in -4..=4 {
                let d = 5. - (i as f32).abs();
                m.block(
                    [0., i as f32 * 0.87 + bob, 0.],
                    [d, 0.91, d],
                    if i % 2 == 0 { 0xcf87ff } else { 0x9141fd },
                );
            }
            for i in 0..9 {
                let a = i as f32 * 0.698 + t;
                let y = (a * 3. + t).sin() * 2.;
                for j in -1..=1 {
                    m.cube(
                        [4.4 * a.cos(), y + j as f32 * 0.59, 4.4 * a.sin()],
                        if j == 0 { 0.86 } else { 0.44 },
                        if i % 2 == 0 { 0x77faff } else { 0xffb7ee },
                    );
                }
            }
        }
        "forest" => {
            m.island(0x71bc61, 0x503541);
            for (x, z, k) in [(-1., -1., 1.28), (2.3, 1., 0.76), (-2.6, 2., 0.46)] {
                let y = -2. + 3.6 * k;
                m.block([x, y - 1.8 * k, z], [1.1 * k, 3.7 * k, 1.1 * k], 0xffe6be);
                m.block([x, y, z], [3.7 * k, k, 3.7 * k], 0xef4835);
                m.block([x, y + k, z], [2.5 * k, k, 2.5 * k], 0xff6742);
                for i in [-1., 1.] {
                    m.cube([x + i * k, y, z + 1.7 * k], 0.61 * k, SNOW);
                    m.cube(
                        [x + i * k * 0.7, y + 1.4 * k, z + i * k * 0.65],
                        0.62 * k,
                        SNOW,
                    );
                }
            }
            for i in 0..34 {
                let a = i as f32;
                let u = a * 2.39 + t * 0.65;
                m.cube(
                    [
                        (a % 6. + 3.) * u.cos(),
                        1. + (u * 1.7 + a).sin() * 3.,
                        5. * u.sin(),
                    ],
                    0.16 + 0.08 * (t * 4. + a).sin(),
                    0xffff70,
                );
            }
        }
        _ => {
            for i in -8..=8 {
                let x = i as f32;
                m.block([x, -2.61, 0.], [0.74, 0.51, 4.], WOOD);
                if i % 4 == 0 {
                    m.block([x, -4.41, 0.], [0.93, 3.2, 2.8], 0x524757);
                }
            }
            let x = (t * 0.84).sin() * 5.;
            for z in [-1.25, 1.25] {
                m.block([0., -2.2, z], [17., 0.32, 0.32], 0xc2bcca);
                for a in [-1.35, 1.35] {
                    m.cube([x + a, -1.56, z], 1., INK);
                    m.cube([x + a, -1.56, z * 1.32], 0.44, GOLD);
                }
            }
            m.block([x, 0., 0.], [4.3, 2.12, 3.], 0x69718a);
            m.block([x, 1., 0.], [4.9, 0.45, 3.65], 0xc7d1eb);
            for i in -1..=1 {
                for j in -1..=1 {
                    m.cube(
                        [x + i as f32, 1.36 + (i == 0) as u8 as f32 * 0.68, j as f32],
                        1.,
                        if (i + j) % 2 == 0 { 0x55efff } else { 0x2592c2 },
                    );
                }
            }
            for i in 0..18 {
                let a = i as f32;
                let f = (a * 0.23 + t * 1.8).fract();
                m.cube(
                    [x - 3. * f * (t * 0.84).cos(), -1.81 + f * (a % 4.), 1.84],
                    0.19 * (1. - f),
                    GOLD,
                );
            }
        }
    }
    m.img
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn snow_seams_match_a_solid_block_during_motion() {
        for frame in 0..144 {
            let t = frame as f32 / SCENE_FPS as f32;
            let world = || World {
                img: egui::ColorImage::new([112, 144], Color32::TRANSPARENT),
                depth: vec![f32::NEG_INFINITY; 112 * 144],
                yaw: (-0.48 + 0.31 * (t * 0.42).sin()).sin_cos(),
                pitch: (0.36 + 0.045 * (t * 0.5).sin()).sin_cos(),
            };
            for (size, cap) in [
                ([6., 1.42, 6.], 0.29),
                ([5.6, 0.65, 4.2], 0.26),
                ([3., 0.87, 3.], 0.25),
            ] {
                let pos = [0., (t * 1.6).sin() * 0.4, 0.];
                let mut split = world();
                split.capped(pos, size, cap, WOOD, SNOW);
                let mut solid = world();
                solid.block(pos, size, WOOD);
                for (a, b) in split.depth.iter().zip(&solid.depth) {
                    assert!(
                        a == b || (a - b).abs() < 0.0001,
                        "frame {frame} depth {a}/{b}"
                    );
                }
                // In each column the white top must never alternate with the base.
                for x in 0..112 {
                    let mut base = false;
                    for y in 0..144 {
                        let pixel = split.img.pixels[y * 112 + x];
                        if pixel == Color32::TRANSPARENT {
                            continue;
                        }
                        if pixel.b() < 120 {
                            base = true
                        } else {
                            assert!(!base, "snow below seam at {x},{y} frame {frame}");
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn scenes_are_distinct_and_animated() {
        let mut frames = std::collections::HashSet::new();
        for palette in crate::theme::PALETTES.iter() {
            let frame = render(palette.id, [384, 144], 0.);
            assert_ne!(frame, render(palette.id, [384, 144], 0.7), "{}", palette.id);
            assert!(frames.insert(frame.pixels));
        }
    }
    #[test]
    fn scene_clock_keeps_24_fps_and_freezes_on_pause() {
        let mut clock = SceneClock::default();
        let mut frames = std::collections::HashSet::new();
        for sample in 0..120 {
            let (frame, delay) = clock.tick(sample as f64 / 120., true);
            assert!(delay.unwrap() <= Duration::from_secs_f64(1. / 24.));
            frames.insert(frame);
        }
        assert_eq!(frames.len(), 24);
        assert_eq!(clock.tick(1., true).0, 24);
        assert_eq!(clock.tick(2., false), (24, None));
        assert_eq!(clock.tick(200., true).0, 24);
        assert_eq!(clock.tick(200.042, true).0, 25);
    }

    #[test]
    fn paused_frame_is_reused() {
        let ctx = egui::Context::default();
        let run = |time, animate| {
            ctx.run(
                egui::RawInput {
                    time: Some(time),
                    focused: true,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| show(ui, animate));
                },
            )
            .textures_delta
            .set
            .into_iter()
            .filter(|(id, _)| *id != egui::TextureId::default())
            .count()
        };
        assert_eq!(run(0., false), 1);
        assert_eq!(run(0.1, false), 0);
        assert_eq!(run(0.2, true), 0);
        assert_eq!(run(0.24, true), 0);
        assert_eq!(run(0.242, true), 1);
        assert_eq!(run(0.25, true), 0);
        assert_eq!(run(0.284, true), 1);
    }
}

#[cfg(test)]
#[test]
fn preview_sheet() {
    let Some(path) = std::env::var_os("OKRUGA_PREVIEW_PNG") else {
        return;
    };
    let mut sheet = image::RgbImage::new(864, 904);
    for (i, palette) in crate::theme::PALETTES.iter().enumerate() {
        let frame = render(palette.id, [428, 144], 0.65);
        for (k, color) in frame.pixels.iter().enumerate() {
            sheet.put_pixel(
                (i % 2 * 436 + k % 428) as u32,
                (i / 2 * 152 + k / 428) as u32,
                image::Rgb([color.r(), color.g(), color.b()]),
            );
        }
    }
    sheet.save(path).unwrap();
}
