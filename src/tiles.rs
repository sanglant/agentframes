use skia_safe::IRect;

/// Set of changed squares of a picture.
pub struct Tiles {
    size: usize,
    cols: usize,
    w: usize,
    h: usize,
    set: Vec<bool>,
}

impl Tiles {
    pub fn new(w: usize, h: usize, size: usize) -> Self {
        let cols = w.div_ceil(size);
        Tiles { size, cols, w, h, set: vec![false; cols * h.div_ceil(size)] }
    }

    pub fn clear(&mut self) {
        self.set.fill(false);
    }

    pub fn mark(&mut self, r: IRect) {
        let Some(r) = IRect::intersect(&r, &IRect::from_wh(self.w as i32, self.h as i32)) else { return };
        for row in r.top as usize / self.size..(r.bottom as usize).div_ceil(self.size) {
            let at = row * self.cols;
            self.set[at + r.left as usize / self.size..at + (r.right as usize).div_ceil(self.size)].fill(true);
        }
    }

    /// Marks the squares whose luma or chroma differs between two 4:2:0 frames.
    pub fn mark_changes(&mut self, a: &[u8], b: &[u8]) {
        let luma = self.w * self.h;
        let mut plane = |from: usize, w: usize, h: usize, size: usize| {
            for y in 0..h {
                let row = from + y * w..from + (y + 1) * w;
                let marks = &mut self.set[y / size * self.cols..][..self.cols];
                for (m, (x, z)) in marks.iter_mut().zip(a[row.clone()].chunks(size).zip(b[row].chunks(size))) {
                    *m = *m || x != z;
                }
            }
        };
        plane(0, self.w, self.h, self.size);
        plane(luma, self.w / 2, self.h / 2, self.size / 2);
        plane(luma + luma / 4, self.w / 2, self.h / 2, self.size / 2);
    }

    /// Marked squares, joined along each row and then with the same stretch of the rows above, up to 128 pixels high.
    pub fn runs(&self) -> Vec<IRect> {
        let mut out: Vec<IRect> = Vec::new();
        for (row, marks) in self.set.chunks(self.cols).enumerate() {
            let (top, bottom) = ((row * self.size) as i32, ((row + 1) * self.size).min(self.h) as i32);
            let mut x = 0;
            while x < self.cols {
                let len = marks[x..].iter().take_while(|m| **m).count();
                if len > 0 {
                    let (left, right) = ((x * self.size) as i32, ((x + len) * self.size).min(self.w) as i32);
                    let above =
                        out.iter_mut().rev().find(|r| r.bottom == top && r.left == left && r.right == right && bottom - r.top <= 128);
                    match above {
                        Some(r) => r.bottom = bottom,
                        None => out.push(IRect::new(left, top, right, bottom)),
                    }
                }
                x += len + 1;
            }
        }
        out
    }
}
