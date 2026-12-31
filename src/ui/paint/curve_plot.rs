use super::*;
use ch270::curves::Point as Node;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Guide {
    pub raw: i32,
    pub filtered: i32,
    pub y: i32,
    pub raw_temp: u16,
    pub filtered_temp: u16,
}

// Only curve edits invalidate the supersampled plot. Telemetry and the
// drag label are composited on top of the cached image at display DPI.
pub(super) struct PlotCache {
    points: Vec<Node>,
    index: usize,
    minimum: u8,
    fixed: Option<u8>,
    image: Box<Surface>,
}
impl Canvas {
    fn curve_image(&self, c: &Editor) {
        let rect = self.rect(X0 - 10, Y0 - 10, X1 - X0 + 20, Y1 - Y0 + 20);
        let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
        let mut slot = self.plot.borrow_mut();
        if slot.as_ref().is_none_or(|cache| {
            cache.points != c.line()
                || cache.index != c.index
                || cache.minimum != c.minimum()
                || cache.fixed != c.fixed()
        }) {
            let Some(large) = Surface::new(self.dc, w * 2, h * 2, self.dpi * 2, false) else {
                self.graph_lines(c);
                return;
            };
            let Some(image) = Surface::new(self.dc, w, h, self.dpi, false) else {
                self.graph_lines(c);
                return;
            };
            unsafe {
                PatBlt(large.canvas.dc, 0, 0, 2 * w, 2 * h, WHITENESS);
                SetViewportOrgEx(large.canvas.dc, -2 * rect.left, -2 * rect.top, null_mut());
                large.canvas.graph_lines(c);
                SetViewportOrgEx(large.canvas.dc, 0, 0, null_mut());
                SetStretchBltMode(image.canvas.dc, HALFTONE);
                SetBrushOrgEx(image.canvas.dc, 0, 0, null_mut());
                if StretchBlt(
                    image.canvas.dc,
                    0,
                    0,
                    w,
                    h,
                    large.canvas.dc,
                    0,
                    0,
                    w * 2,
                    h * 2,
                    SRCCOPY,
                ) == 0
                {
                    self.graph_lines(c);
                    return;
                }
            }
            *slot = Some(PlotCache {
                points: c.line().to_vec(),
                index: c.index,
                minimum: c.minimum(),
                fixed: c.fixed(),
                image: Box::new(image),
            });
        }
        if let Some(cache) = slot.as_ref() {
            unsafe {
                BitBlt(
                    self.dc,
                    rect.left,
                    rect.top,
                    w,
                    h,
                    cache.image.canvas.dc,
                    0,
                    0,
                    SRCCOPY,
                );
            }
        }
    }

    fn graph_lines(&self, c: &Editor) {
        let points = c.line();
        let mut path = Vec::with_capacity(points.len() + 4);
        if c.fixed().is_none() {
            path.push((X0, position(points[0]).1));
            path.extend(points.iter().copied().map(position));
            path.push((X1, path.last().unwrap().1));
            path.extend([(X1, Y1), (X0, Y1)]);
            self.poly(&path, 0xe8f8f4);
            path.truncate(path.len() - 2);
        }
        for temp in (20..=100).step_by(10) {
            let (x, _) = position(Node { temp, duty: 0 });
            self.block(x, Y0, 1, Y1 - Y0, 0, 0xe3efed);
        }
        for duty in (0..=100).step_by(20) {
            let (_, y) = position(Node { temp: 20, duty });
            self.block(X0, y, X1 - X0, 1, 0, RULE);
        }
        let floor = position(Node {
            temp: 20,
            duty: c.minimum(),
        })
        .1;
        for x in (X0..X1 - 4).step_by(8) {
            self.block(x, floor, 4, 1, 0, 0x93a8a7);
        }
        if let Some(duty) = c.fixed() {
            let (_, y) = position(Node { temp: 20, duty });
            self.block(X0, y - 1, X1 - X0, 3, 1, TEAL);
            self.block((X0 + X1) / 2 - 6, y - 6, 12, 12, 6, TEAL);
        } else {
            self.curve_path(&path, TEAL);
            for (i, &node) in points.iter().enumerate() {
                let (x, y) = position(node);
                let r = if i == c.index { 9 } else { 6 };
                self.block(x - r, y - r, 2 * r, 2 * r, r, TEAL);
                self.block(
                    x - r + 2,
                    y - r + 2,
                    2 * r - 4,
                    2 * r - 4,
                    r - 2,
                    if i == c.index { ACCENT } else { BACK },
                );
            }
        }
    }
    pub(super) fn draw_graph(&self, c: &Editor, cursor: Option<Guide>) {
        // During capture, draw directly into the existing window buffer. Build
        // the antialiased cache only once, after the pointer is released.
        if c.dragging() {
            self.graph_lines(c);
        } else {
            self.curve_image(c);
        }
        if c.dragging() {
            let p = c.point();
            let (mut x, y) = position(p);
            let caption = if c.fixed().is_some() {
                x = (X0 + X1) / 2;
                format!("固定  {}%", p.duty)
            } else {
                format!("{} °C   ·   {}%", p.temp, p.duty)
            };
            let bx = (x - 63).clamp(X0, X1 - 126);
            let by = if y < Y0 + 52 { y + 17 } else { y - 48 };
            self.block(bx, by, 126, 31, 8, INK);
            self.text((bx, by, 126, 31), &caption, 14, true, BACK, DT_CENTER);
        } else if let Some(g) = cursor {
            for v in (Y0..Y1 - 2).step_by(6) {
                self.block(g.raw, v, 1, 3, 0, 0xdd883a);
            }
            let (x, y) = (g.filtered, g.y);
            for v in (y + 6..Y1 - 2).step_by(6) {
                self.block(x, v, 1, 3, 0, TEAL);
            }
            self.block(x - 6, y - 6, 12, 12, 6, BACK);
            self.block(x - 4, y - 4, 8, 8, 4, TEAL);
        }
    }
    fn curve_path(&self, path: &[(i32, i32)], ink: u32) {
        let points: Vec<_> = path
            .iter()
            .map(|&(x, y)| POINT {
                x: self.s(x),
                y: self.s(y),
            })
            .collect();
        unsafe {
            let pen = CreatePen(PS_SOLID, self.s(2), color(ink));
            if !pen.is_null() {
                let old = SelectObject(self.dc, pen);
                Polyline(self.dc, points.as_ptr(), points.len() as i32);
                SelectObject(self.dc, old);
                DeleteObject(pen);
            }
        }
    }
}
