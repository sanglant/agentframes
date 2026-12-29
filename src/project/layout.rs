//! Turns one scene into boxes in film coordinates: sizes from the innermost out, then places from the outermost in.

use std::collections::BTreeMap;

use super::check::{Finding, Severity};
use super::content::{Builder, Node, Text};
use super::format::{Align, Element, Kind, Pad, Place, Scene, Script, Size, Stack, Template, TextStyle, Valign};
use super::lines::{broken, Broken};
use super::variant::Output;
use super::voice::Spoken;
use crate::draw::Assets;
use crate::model::Span;

/// The film a scene is part of, as one output sees it.
pub struct Context<'a> {
    pub script: &'a Script,
    pub template: &'a Template,
    pub output: &'a Output,
    /// Holds the fonts of the template under their names there.
    pub assets: &'a Assets<'a>,
    /// The voices by scene id.
    pub spoken: &'a BTreeMap<String, Spoken>,
    /// Width and height of the film.
    pub format: (usize, usize),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone)]
pub struct Line {
    pub spans: Vec<Span>,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// An element with its place in the film.
#[derive(Clone)]
pub struct Placed {
    /// The element's id, inside a repeat or captions as `chapters/filter/label`.
    pub id: String,
    /// With states and overrides applied, colours as hex, and `src` filled from its field. `children` and `item` are empty.
    pub element: Element,
    pub rect: Rect,
    /// The lines that have letters.
    pub lines: Vec<Line>,
    pub children: Vec<Placed>,
    /// For the outermost element of a caption: when it starts and ends, in seconds of the scene.
    pub item: Option<(f64, f64)>,
}

impl Placed {
    /// The box around the letters.
    pub fn lines_area(&self) -> Option<Rect> {
        let around = |a: Rect, b: Rect| {
            let (x, y) = (a.x.min(b.x), a.y.min(b.y));
            Rect { x, y, w: (a.x + a.w).max(b.x + b.w) - x, h: (a.y + a.h).max(b.y + b.h) - y }
        };
        self.lines.iter().map(|line| Rect { x: line.x, y: line.y, w: line.w, h: line.h }).reduce(around)
    }

    pub fn words(&self) -> String {
        self.lines.iter().flat_map(|line| &line.spans).map(|span| span.text.as_str()).collect::<Vec<_>>().join(" ")
    }
}

/// The elements of a scene, bottom first, and what is wrong with them.
pub fn place(cx: &Context, scene: &Scene) -> (Vec<Placed>, Vec<Finding>) {
    let mut builder = Builder::new(cx, scene);
    let mut nodes = builder.nodes();
    let film = [cx.format.0 as f32, cx.format.1 as f32];
    for node in &mut nodes {
        builder.measure_inside(node, film, [false; 2]);
        node.align_captions([Place::Start; 2]);
    }
    let placed = nodes.into_iter().map(|node| node.placed([0.0; 2])).collect();
    (placed, builder.found)
}

/// Elements of the film itself, placed as they look during this scene, whose fields they can show.
pub fn place_over(cx: &Context, scene: &Scene, elements: &[Element]) -> (Vec<Placed>, Vec<Finding>) {
    // The changes a scene makes are for its own elements.
    let scene = Scene { overrides: Default::default(), ..scene.clone() };
    let mut builder = Builder::new(cx, &scene);
    let mut nodes = builder.over(elements);
    let film = [cx.format.0 as f32, cx.format.1 as f32];
    for node in &mut nodes {
        builder.measure_inside(node, film, [false; 2]);
        node.align_captions([Place::Start; 2]);
    }
    let placed = nodes.into_iter().map(|node| node.placed([0.0; 2])).collect();
    (placed, builder.found)
}

/// Sizes and offsets. Pairs are `[along x, along y]`, so rows and columns share the code.
impl Builder<'_> {
    /// Measures a child that keeps its own x and y in a parent with this room.
    fn measure_inside(&mut self, node: &mut Node, room: [f32; 2], fit: [bool; 2]) {
        node.offset = [node.element.x.unwrap_or_default(), node.element.y.unwrap_or_default()];
        self.measure(node, [0, 1].map(|axis| (room[axis] - node.offset[axis]).max(0.0)), fit);
    }

    /// `room` is what the parent has left. With `fit`, texts and groups without a size are as large as their content instead.
    fn measure(&mut self, node: &mut Node, room: [f32; 2], fit: [bool; 2]) {
        let is_text = node.text.is_some();
        let holds = is_text || matches!(node.element.kind, Kind::Group | Kind::Repeat | Kind::Captions);
        let asked = [node.element.w, node.element.h];
        let own = [0, 1].map(|axis| match asked[axis] {
            Some(Size::Px(px)) => Some(px),
            Some(Size::Hug) => None,
            Some(Size::Fill) => Some(room[axis]),
            None if is_text && axis == 1 => None,
            None if holds => (!fit[axis]).then_some(room[axis]),
            None => Some(0.0),
        });
        let content = if is_text { self.break_lines(node, own, room[0]) } else { self.arrange(node, own, room) };
        node.size = [0, 1].map(|axis| own[axis].unwrap_or(content[axis]));
        node.hugs = own.map(|size| size.is_none());
    }

    fn break_lines(&mut self, node: &mut Node, own: [Option<f32>; 2], room: f32) -> [f32; 2] {
        let Some(text) = &mut node.text else { return [0.0; 2] };
        let TextStyle { font, size, spacing, line_height, .. } = text.style;
        let limit = own[0].unwrap_or(room);
        text.lines = broken(&text.runs, limit, |line| self.cx.assets.text_width(font, *size, *spacing, line));
        let widest = text.lines.iter().map(|line| line.width).fold(0.0, f32::max);
        let count = text.lines.len();
        let height = count as f32 * size * line_height;

        let mut problems = Vec::new();
        if let Some(line) = text.lines.iter().find(|line| line.width > limit) {
            let words: String = line.spans.iter().map(|span| span.text.as_str()).collect();
            problems.push(format!("\"{words}\" is {:.0} px wide, the box {limit:.0} px", line.width.ceil()));
        }
        // The room between lines may stick out of the box, letters may not.
        let letters = height - (size * line_height - size).max(0.0);
        if let Some(max) = node.element.max_lines.filter(|max| count > *max) {
            problems.push(format!("the text needs {count} lines and {height:.0} px of height, {max} lines are allowed"));
        } else if let Some(h) = own[1].filter(|h| letters > *h) {
            problems.push(format!("the text needs {count} lines and {height:.0} px of height, the box has {h:.0} px"));
        }
        if !problems.is_empty() {
            self.note(
                "text-overflow",
                Some(&node.id),
                problems.join("; "),
                "shorten the text, or give it more room or a smaller style".into(),
            );
            self.found.last_mut().expect("just added").severity = Severity::Warning;
        }
        [widest, height]
    }

    /// Measures the children, sets their offsets and returns the size of all of them with padding.
    fn arrange(&mut self, node: &mut Node, own: [Option<f32>; 2], room: [f32; 2]) -> [f32; 2] {
        let Element { row, column, gap, .. } = &node.element;
        let is_repeat = node.element.kind == Kind::Repeat;
        let along = usize::from(column.is_some());
        let stack = column.as_ref().or(row.as_ref());
        let Pad { x, y } = stack.map(|stack| stack.pad).unwrap_or_default();
        let pad = [x, y];
        let fit = own.map(|size| size.is_none());
        let inner = own.map(|size| size.unwrap_or_default());
        let inner = [0, 1].map(|axis| (if fit[axis] { room[axis] } else { inner[axis] } - 2.0 * pad[axis]).max(0.0));
        let gap = gap.or(stack.map(|stack| stack.gap)).unwrap_or_default();

        let content = if is_repeat {
            self.share(&mut node.children, along, gap, inner, fit)
        } else if let Some(stack) = stack {
            self.stack(&mut node.children, along, stack, inner, fit)
        } else {
            self.freely(&mut node.children, inner, fit)
        };
        for child in &mut node.children {
            child.offset = [0, 1].map(|axis| child.offset[axis] + pad[axis]);
        }
        [0, 1].map(|axis| content[axis] + 2.0 * pad[axis])
    }

    fn freely(&mut self, children: &mut [Node], inner: [f32; 2], fit: [bool; 2]) -> [f32; 2] {
        let mut content = [0.0; 2];
        for turn in [false, true] {
            for child in children.iter_mut().filter(|child| waits(child, fit) == turn) {
                let room = self.room_to_fill(child, inner, fit, content);
                self.measure_inside(child, room, fit);
            }
            content = [0, 1].map(|axis| children.iter().map(|child| child.offset[axis] + child.size[axis]).fold(0.0, f32::max));
        }
        content
    }

    /// The room for a child. One that fills a box without a size of its own gets `content`, the size of the others.
    fn room_to_fill(&mut self, child: &Node, room: [f32; 2], fit: [bool; 2], content: [f32; 2]) -> [f32; 2] {
        let mut room = room;
        for (axis, side) in ["width", "height"].into_iter().enumerate() {
            if fills(child, axis) && fit[axis] {
                let message = format!("the {side} is \"fill\", but the {side} of the box around it comes from its content");
                let fix = format!("give the box around it a {side}, or this element a number");
                self.note("invalid-value", Some(&child.id), message, fix);
                room[axis] = content[axis];
            }
        }
        room
    }

    /// Gives every child an equal part of the box.
    fn share(&mut self, children: &mut [Node], along: usize, gap: f32, inner: [f32; 2], fit: [bool; 2]) -> [f32; 2] {
        let count = children.len() as f32;
        let gaps = gap * (count - 1.0).max(0.0);
        let mut cell = inner;
        cell[along] = ((inner[along] - gaps) / count.max(1.0)).max(0.0);
        let mut content = self.freely(children, cell, fit);
        if fit[along] {
            cell[along] = content[along];
        }
        for (i, child) in children.iter_mut().enumerate() {
            child.offset[along] += i as f32 * (cell[along] + gap);
        }
        content[along] = count * cell[along] + gaps;
        content
    }

    /// Puts the children one after the other. Those that adapt to the room get what the others leave, and those that fill
    /// share the rest.
    fn stack(&mut self, children: &mut [Node], along: usize, stack: &Stack, inner: [f32; 2], fit: [bool; 2]) -> [f32; 2] {
        let across = 1 - along;
        let gaps = stack.gap * children.len().saturating_sub(1) as f32;
        let adapts = |node: &Node| {
            let size = if along == 0 { node.element.w } else { node.element.h };
            !matches!(size, Some(Size::Px(_))) && (node.text.is_some() || !node.children.is_empty())
        };
        let turn = |node: &Node| {
            if fills(node, along) {
                3
            } else if waits(node, fit) {
                2
            } else {
                usize::from(adapts(node))
            }
        };
        let mut left = inner;
        left[along] -= gaps;
        let mut largest = [0.0; 2];
        for now in 0..3 {
            for child in children.iter_mut().filter(|child| turn(child) == now) {
                let room = self.room_to_fill(child, left.map(|room| room.max(0.0)), fit, largest);
                self.measure(child, room, [true; 2]);
                left[along] -= child.size[along];
                largest[across] = child.size[across].max(largest[across]);
            }
        }
        left[along] /= children.iter().filter(|child| turn(child) == 3).count().max(1) as f32;
        for child in children.iter_mut().filter(|child| turn(child) == 3) {
            let room = self.room_to_fill(child, left.map(|room| room.max(0.0)), fit, largest);
            self.measure(child, room, [true; 2]);
        }
        let mut content = [0.0; 2];
        content[along] = children.iter().map(|child| child.size[along]).sum::<f32>() + gaps;
        content[across] = children.iter().map(|child| child.size[across]).fold(0.0, f32::max);

        let size = [0, 1].map(|axis| if fit[axis] { content[axis] } else { inner[axis] });
        let mut at = (size[along] - content[along]) * share(stack.justify);
        for child in children {
            child.offset[along] = at;
            child.offset[across] = (size[across] - child.size[across]) * share(stack.align);
            at += child.size[along] + stack.gap;
        }
        content
    }
}

/// How much of the room that is left goes before the content.
fn share(place: Place) -> f32 {
    match place {
        Place::Start => 0.0,
        Place::Center => 0.5,
        Place::End => 1.0,
    }
}

fn fills(node: &Node, axis: usize) -> bool {
    [node.element.w, node.element.h][axis] == Some(Size::Fill)
}

/// Whether the size of the others has to be known first, because the box around has none of its own.
fn waits(node: &Node, fit: [bool; 2]) -> bool {
    (0..2).any(|axis| fit[axis] && fills(node, axis))
}

impl Node<'_> {
    /// Captions are measured together, but seen one at a time: each moves to where it would stand without the others.
    /// `places` tells how the box around aligns this one.
    fn align_captions(&mut self, places: [Place; 2]) {
        let Element { kind, row, column, align, valign, .. } = &self.element;
        let mut inside = [Place::Start; 2];
        if *kind == Kind::Captions {
            let own = [
                align.map_or(Place::Start, |align| match align {
                    Align::Left => Place::Start,
                    Align::Center => Place::Center,
                    Align::Right => Place::End,
                }),
                valign.map_or(Place::Start, |valign| match valign {
                    Valign::Top => Place::Start,
                    Valign::Middle => Place::Center,
                    Valign::Bottom => Place::End,
                }),
            ];
            for axis in (0..2).filter(|axis| self.hugs[*axis]) {
                let place = if places[axis] == Place::Start { own[axis] } else { places[axis] };
                for caption in &mut self.children {
                    caption.offset[axis] += (self.size[axis] - caption.offset[axis] - caption.size[axis]) * share(place);
                }
            }
        } else if let Some(stack) = column.as_ref().or(row.as_ref()).filter(|_| *kind != Kind::Repeat) {
            inside = if column.is_some() { [stack.align, stack.justify] } else { [stack.justify, stack.align] };
        }
        // A group that shows nothing else is as large as the caption of the moment, so the box around it aligns the caption.
        if *kind == Kind::Group && self.children.len() == 1 {
            inside = [0, 1].map(|axis| if self.hugs[axis] { places[axis] } else { inside[axis] });
        }
        self.children.iter_mut().for_each(|child| child.align_captions(inside));
    }

    /// `corner` is that of the parent's box.
    fn placed(self, corner: [f32; 2]) -> Placed {
        let at = [0, 1].map(|axis| corner[axis] + self.offset[axis]);
        let lines = self.text.map(|text| lines(text, &self.element, at, self.size)).unwrap_or_default();
        let side = |axis: usize| {
            let (from, size) = (at[axis], self.size[axis]);
            let snapped = |snap: fn(f32) -> f32| (snap(from), snap(from + size) - snap(from));
            match self.element.kind {
                // The engine copies the pixels of a clip, and two neighbours share one colour value.
                Kind::Clip => snapped(|edge| (edge / 2.0).round() * 2.0),
                Kind::Text => (from, size),
                _ if self.hugs[axis] => snapped(f32::round),
                _ => (from, size),
            }
        };
        let [(x, w), (y, h)] = [side(0), side(1)];
        // The children keep their places from before the rounding.
        let children = self.children.into_iter().map(|child| child.placed(at)).collect();
        Placed { id: self.id, element: self.element, rect: Rect { x, y, w, h }, lines, children, item: self.item }
    }
}

fn lines(text: Text, element: &Element, at: [f32; 2], size: [f32; 2]) -> Vec<Line> {
    let h = text.style.size * text.style.line_height;
    let free = size[1] - text.lines.len() as f32 * h;
    let top = at[1]
        + match element.valign.unwrap_or(Valign::Top) {
            Valign::Top => 0.0,
            Valign::Middle => free / 2.0,
            Valign::Bottom => free,
        };
    let line = |(i, line): (usize, Broken)| {
        let free = size[0] - line.width;
        let x = match element.align.unwrap_or(Align::Left) {
            Align::Left => 0.0,
            Align::Center => free / 2.0,
            Align::Right => free,
        };
        Line { spans: line.spans, x: at[0] + x, y: top + i as f32 * h, w: line.width, h }
    };
    text.lines.into_iter().enumerate().filter(|(_, line)| !line.spans.is_empty()).map(line).collect()
}
