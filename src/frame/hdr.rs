//! The frames of an HDR film. Every clip is drawn, so that it looks the same wherever it moves, and what HDR clips show beyond an SDR
//! picture is a second plate (see `crate::hdr`).

use super::*;
use crate::hdr;

/// The film with all layers of a scene on one side, because nothing is copied in between them.
pub fn flat(film: &Film) -> Result<Film> {
    let mut film = film.clone();
    for scene in &mut film.scenes {
        anyhow::ensure!(scene.video.is_none(), "scene `{}`: an HDR film draws its clips, so `video` has to be a node", scene.id);
        scene.under.append(&mut scene.over);
    }
    Ok(film)
}

pub struct HdrRenderer<'a> {
    scene: &'a Scene,
    fps: f64,
    w: usize,
    h: usize,
    assets: Assets<'a>,
    picture: Plate<'a>,
    /// Made when the first HDR clip is seen.
    light: Option<Plate<'a>>,
    is_lit: bool,
    /// 4:2:0 of 10 bits.
    out: Vec<u8>,
    reels: Vec<Playing<'a>>,
    before: Option<f64>,
    pub painted_px: u64,
}

impl<'a> HdrRenderer<'a> {
    pub fn new(film: &Film, scene: &'a Scene, base: &Path, scale: usize, shared: &'a Shared) -> Result<Self> {
        let (w, h) = (film.width * scale, film.height * scale);
        let assets = Assets::new(base, &film.fonts, film.fps, shared)?;
        Ok(HdrRenderer {
            scene,
            fps: film.fps,
            w,
            h,
            picture: Plate::new(&scene.under, w, h, Matrix::scale((scale as f32, scale as f32)), &assets),
            light: None,
            is_lit: false,
            out: vec![0; w * h * 3],
            reels: playing(scene, base),
            before: None,
            painted_px: 0,
            assets,
        })
    }

    pub fn pixels(&self) -> &[u8] {
        &self.out
    }

    pub fn advance(&mut self, i: usize) -> Result<()> {
        let t = self.scene.phase + i as f64 / self.fps;
        for playing in &mut self.reels {
            playing.advance(t, self.fps, &self.assets)?;
        }
        let screen = IRect::from_wh(self.w as i32, self.h as i32);
        let mut changed = self.picture.update(self.before, t, &self.assets);
        let was_lit = std::mem::replace(&mut self.is_lit, !self.assets.rests.borrow().is_empty());
        if self.is_lit {
            self.assets.light.set(true);
            let plate = self.light.get_or_insert_with(|| Plate::new(self.picture.nodes, self.w, self.h, self.picture.ctm, &self.assets));
            changed.extend(plate.update(self.before.filter(|_| was_lit), t, &self.assets));
            self.assets.light.set(false);
        } else if was_lit {
            changed.push(screen);
        }
        self.before = Some(t);
        let light = self.light.as_ref().filter(|_| self.is_lit).map(|plate| &plate.px[..]);
        for r in merge(changed, screen) {
            self.painted_px += (r.width() * r.height()) as u64;
            hdr::join(&self.picture.px, light, &mut self.out, self.w, self.h, r);
        }
        Ok(())
    }
}
