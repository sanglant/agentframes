use std::collections::BTreeMap;
use std::path::Path;

use agentframes::draw::{Assets, Shared};
use agentframes::model::{Fill, Font};
use agentframes::project::check::{Finding, Severity};
use agentframes::project::layout::{self, Context, Line, Placed};
use agentframes::project::variant;
use agentframes::project::voice::Spoken;
use agentframes::project::Project;
use serde_json::{json, Value};

const WIDE: &str = "en-wide";

/// Runs `f` with the fixture font as `jost`, the way `place` gets it.
fn with_assets<T>(f: impl FnOnce(&Assets) -> T) -> T {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fonts");
    let fonts = BTreeMap::from([("jost".to_string(), Font::File("Jost-VariableFont_wght.ttf".into()))]);
    let shared = Shared::default();
    f(&Assets::new(&base, &fonts, 30.0, &shared).unwrap())
}

fn width(size: f32, spacing: f32, text: &str) -> f32 {
    with_assets(|assets| assets.text_width("jost", size, spacing, text))
}

/// A film with a horizontal and a vertical output, and the text styles `plain` (40 px, lines of 50 px) and `loud`.
fn film(layouts: Value, scenes: Value) -> Project {
    let script = json!({
        "fps": 30, "languages": ["en"], "outputs": ["en-wide", "en-tall"], "scenes": scenes,
        "formats": [{"name": "wide", "w": 1920, "h": 1080}, {"name": "tall", "w": 1080, "h": 1920}],
    });
    let mut wrapped = serde_json::Map::new();
    for (name, elements) in layouts.as_object().unwrap() {
        wrapped.insert(name.clone(), json!({"formats": ["wide", "tall"], "elements": elements}));
    }
    let template = json!({
        "tokens": {
            "colors": {"ink": "#050a27", "orange": "#f89632"},
            "fonts": {"jost": "Jost-VariableFont_wght.ttf"},
            "text": {
                "plain": {"font": "jost", "size": 40, "line_height": 1.25, "color": "ink"},
                "loud": {"font": "jost", "size": 40, "color": "ink", "case": "upper"},
                "lost": {"font": "missing", "size": 40, "color": "ink"},
            },
        },
        "layouts": wrapped,
    });
    Project { dir: ".".into(), script, template }
}

fn placed_with(film: &Project, output: &str, scene: &str, spoken: &BTreeMap<String, Spoken>) -> (Vec<Placed>, Vec<Finding>) {
    let output = variant::outputs(&film.script).unwrap().into_iter().find(|o| o.name == output).unwrap();
    let (script, template) = film.typed(&output).unwrap();
    let format = script.formats.iter().find(|f| f.name == output.format).map(|f| (f.w, f.h)).unwrap();
    let scene = script.scenes.iter().find(|s| s.id == scene).unwrap();
    with_assets(|assets| layout::place(&Context { script: &script, template: &template, output: &output, assets, spoken, format }, scene))
}

fn placed(film: &Project, output: &str, scene: &str) -> (Vec<Placed>, Vec<Finding>) {
    placed_with(film, output, scene, &BTreeMap::new())
}

fn scene(rest: Value) -> Value {
    let mut scene = json!({"id": "a", "layout": "main", "length": 2});
    scene.as_object_mut().unwrap().extend(rest.as_object().unwrap().clone());
    scene
}

/// One scene with these elements, in the horizontal output.
fn place(elements: Value, rest: Value) -> (Vec<Placed>, Vec<Finding>) {
    placed(&film(json!({"main": elements}), json!([scene(rest)])), WIDE, "a")
}

/// As `place`, for a scene without any fault.
fn clean(elements: Value, rest: Value) -> Vec<Placed> {
    let (placed, found) = place(elements, rest);
    assert_eq!(found, []);
    placed
}

fn all(placed: &[Placed]) -> Vec<&Placed> {
    placed.iter().flat_map(|p| std::iter::once(p).chain(all(&p.children))).collect()
}

#[track_caller]
fn get<'a>(placed: &'a [Placed], id: &str) -> &'a Placed {
    let known = all(placed);
    known.iter().find(|p| p.id == id).unwrap_or_else(|| panic!("no {id} in {:?}", known.iter().map(|p| &p.id).collect::<Vec<_>>()))
}

fn ids(placed: &[Placed]) -> Vec<&str> {
    placed.iter().map(|p| p.id.as_str()).collect()
}

#[track_caller]
fn is_at(placed: &Placed, want: [f32; 4]) {
    near([placed.rect.x, placed.rect.y, placed.rect.w, placed.rect.h], want, &placed.id);
}

#[track_caller]
fn near<const N: usize>(got: [f32; N], want: [f32; N], what: &str) {
    assert!(got.iter().zip(want).all(|(g, w)| (g - w).abs() < 0.001), "{what}: {got:?}, wanted {want:?}");
}

fn said(line: &Line) -> String {
    line.spans.iter().map(|span| span.text.as_str()).collect()
}

fn lines(placed: &Placed) -> Vec<String> {
    placed.lines.iter().map(said).collect()
}

fn hex(fill: &Fill) -> &str {
    match fill {
        Fill::Solid(hex) => hex,
        Fill::Linear { .. } => "gradient",
    }
}

fn codes(found: &[Finding]) -> Vec<(&str, Option<&str>)> {
    found.iter().map(|f| (f.code, f.element.as_deref())).collect()
}

fn text(id: &str, words: &str, rest: Value) -> Value {
    let mut element = json!({"id": id, "kind": "text", "style": "plain", "content": [{"text": words}]});
    element.as_object_mut().unwrap().extend(rest.as_object().unwrap().clone());
    element
}

fn rule(id: &str, w: f32) -> Value {
    json!({"id": id, "kind": "rect", "w": w, "h": 3, "fill": "ink"})
}

#[test]
fn relative_boxes() {
    let placed = clean(
        json!([{"id": "card", "kind": "group", "x": 90, "y": 10, "w": 500, "h": 300, "children": [
            {"id": "dot", "kind": "rect", "x": 5, "y": 5, "w": 8, "h": 8, "fill": "ink"},
            {"id": "bare", "kind": "rect", "fill": "ink"},
            text("label", "Hello", json!({"x": 40, "y": 7})),
            {"id": "inner", "kind": "group", "x": 20, "y": 30, "children": [rule("deep", 4.0)]},
        ]}]),
        json!({}),
    );
    is_at(get(&placed, "card"), [90.0, 10.0, 500.0, 300.0]);
    is_at(get(&placed, "dot"), [95.0, 15.0, 8.0, 8.0]);
    is_at(get(&placed, "bare"), [90.0, 10.0, 0.0, 0.0]);
    is_at(get(&placed, "label"), [130.0, 17.0, 460.0, 50.0]);
    is_at(get(&placed, "inner"), [110.0, 40.0, 480.0, 270.0]);
    is_at(get(&placed, "deep"), [110.0, 40.0, 4.0, 3.0]);
    assert!(get(&placed, "card").element.children.is_empty(), "the children are in `children` only");
}

#[test]
fn hug_pill() {
    let placed = clean(
        json!([{"id": "line", "kind": "group", "y": 900, "h": 100, "row": {"justify": "center"}, "children": [
            {"id": "pill", "kind": "rect", "fill": "ink", "w": "hug", "h": "hug", "column": {"pad": [16, 40]},
             "children": [text("label", "Hello", json!({}))]}]}]),
        json!({}),
    );
    let w = width(40.0, 0.0, "Hello");
    let left = 960.0 - (w + 80.0) / 2.0;
    let pill = get(&placed, "pill").rect;
    near([pill.x, pill.x + pill.w, pill.y, pill.h], [left.round(), (left + w + 80.0).round(), 900.0, 82.0], "pill");
    // The text keeps the place it had before the pill was rounded.
    is_at(get(&placed, "label"), [left + 40.0, 916.0, w, 50.0]);
    let line = &get(&placed, "label").lines[0];
    near([line.x, line.y, line.w, line.h], [left + 40.0, 916.0, w, 50.0], "line");
}

#[test]
fn label_with_rules() {
    let row = json!([{"id": "label", "kind": "group", "h": 50, "row": {"gap": 32, "align": "center", "justify": "center"}, "children": [
        {"id": "left", "kind": "rect", "x": 500, "y": 500, "w": 72, "h": 4, "fill": "ink"},
        text("word", "Games", json!({})),
        {"id": "gone", "kind": "rect", "w": 300, "h": 4, "hidden": true},
        {"id": "right", "kind": "rect", "w": 72, "h": 4, "fill": "ink"}]}]);
    let placed = clean(row, json!({}));
    let w = width(40.0, 0.0, "Games");
    let x = 960.0 - (72.0 + 32.0 + w + 32.0 + 72.0) / 2.0;
    is_at(get(&placed, "left"), [x, 23.0, 72.0, 4.0]);
    is_at(get(&placed, "word"), [x + 104.0, 0.0, w, 50.0]);
    is_at(get(&placed, "right"), [x + 104.0 + w + 32.0, 23.0, 72.0, 4.0]);
    assert_eq!(ids(&placed[0].children), ["left", "word", "right"], "hidden elements take no room");
}

#[test]
fn text_in_a_row_gets_the_room_the_others_leave() {
    let placed = clean(
        json!([{"id": "row", "kind": "group", "w": 400, "h": 200, "row": {"gap": 20, "pad": 10}, "children": [
            text("words", "One two three four five six", json!({})), rule("rule", 100.0)]}]),
        json!({}),
    );
    let words = get(&placed, "words");
    assert!(words.lines.len() > 1 && words.rect.w <= 260.0, "{:?}", words.rect);
    is_at(get(&placed, "rule"), [10.0 + words.rect.w + 20.0, 10.0, 100.0, 3.0]);
}

#[test]
fn column_places() {
    let place = |align: &str, justify: &str| {
        let column = json!({"gap": 10, "align": align, "justify": justify, "pad": 5});
        let placed = clean(
            json!([{"id": "box", "kind": "group", "w": 200, "h": 100, "column": column, "children": [rule("a", 50.0), rule("b", 90.0)]}]),
            json!({}),
        );
        ["a", "b"].map(|id| (get(&placed, id).rect.x, get(&placed, id).rect.y))
    };
    assert_eq!(place("start", "start"), [(5.0, 5.0), (5.0, 18.0)]);
    assert_eq!(place("center", "center"), [(75.0, 42.0), (55.0, 55.0)]);
    assert_eq!(place("end", "end"), [(145.0, 79.0), (105.0, 92.0)]);
}

#[test]
fn wrap_and_align() {
    let words = "One dashboard shows every domain you track, grouped your way";
    let place = |align: &str| clean(json!([text("t", words, json!({"x": 100, "y": 20, "w": 400, "align": align}))]), json!({})).remove(0);
    let right = place("right");
    assert!(right.lines.len() > 2);
    assert_eq!(lines(&right).join(" "), words);
    for (i, line) in right.lines.iter().enumerate() {
        assert!(line.w <= 400.0 && (line.x + line.w - 500.0).abs() < 0.001, "{} {}", line.x, line.w);
        near([line.y, line.h], [20.0 + 50.0 * i as f32, 50.0], "line");
        assert!((line.w - width(40.0, 0.0, &said(line))).abs() < 0.001, "spaces at the ends do not count");
    }
    is_at(&right, [100.0, 20.0, 400.0, 50.0 * right.lines.len() as f32]);
    assert!(place("center").lines.iter().all(|line| (line.x + line.w / 2.0 - 300.0).abs() < 0.001));
    assert!(place("left").lines.iter().all(|line| line.x == 100.0));
}

#[test]
fn valign_in_a_higher_box() {
    let top = |valign: &str| {
        let placed = clean(json!([text("t", "one\ntwo", json!({"y": 10, "h": 300, "valign": valign}))]), json!({}));
        (placed[0].lines[0].y, placed[0].lines[1].y)
    };
    assert_eq!([top("top"), top("middle"), top("bottom")], [(10.0, 60.0), (110.0, 160.0), (210.0, 260.0)]);
}

#[test]
fn where_lines_break() {
    let broken = |words: &str, w: f32| lines(&place(json!([text("t", words, json!({"w": w}))]), json!({})).0[0]);
    let narrow = 1.0;
    assert_eq!(broken("self-serve plan", narrow), ["self-", "serve", "plan"]);
    assert_eq!(broken("10\u{a0}000 keywords", narrow), ["10\u{a0}000", "keywords"]);
    assert_eq!(broken("a - b -5 --x", narrow), ["a", "-", "b", "-5", "--x"]);
    assert_eq!(broken("  one   two  ", 1900.0), ["one   two"]);
    assert_eq!(broken("  one   two  ", narrow), ["one", "two"]);
    assert_eq!(broken("one\ntwo\r\nthree", 1900.0), ["one", "two", "three"]);
    assert_eq!(broken("one\ttwo", 1900.0), ["one two"]);

    let gap = clean(json!([text("t", "one\n\ntwo", json!({}))]), json!({}));
    assert_eq!(lines(&gap[0]), ["one", "two"], "a line without text is only room");
    assert_eq!((gap[0].lines[1].y, gap[0].rect.h), (100.0, 150.0));
    let empty = clean(json!([text("t", "", json!({}))]), json!({}));
    assert_eq!((empty[0].lines.len(), empty[0].rect.h), (0, 0.0));
}

#[test]
fn long_word() {
    let long = "Donaudampfschifffahrtsgesellschaft";
    let (placed, found) = place(json!([text("t", &format!("The {long} ship"), json!({"w": 300}))]), json!({}));
    assert_eq!(lines(&placed[0]), ["The", long, "ship"]);
    assert_eq!(codes(&found), [("text-overflow", Some("t"))]);
    assert_eq!((found[0].severity, found[0].scene.as_deref()), (Severity::Warning, Some("a")));
    assert_eq!(found[0].outputs, [WIDE]);
    assert!(found[0].message.contains(long) && found[0].fix.is_some(), "{}", found[0].message);
}

#[test]
fn max_lines() {
    let element = |max: usize| json!([text("t", "one\ntwo\nthree", json!({"w": 400, "max_lines": max}))]);
    let (placed, found) = place(element(2), json!({}));
    assert_eq!(lines(&placed[0]), ["one", "two", "three"]);
    assert_eq!(codes(&found), [("text-overflow", Some("t"))]);
    assert!(found[0].message.contains("150"), "{}", found[0].message);
    assert_eq!(place(element(3), json!({})).1, []);
}

#[test]
fn text_higher_than_its_box() {
    let found = |h: f32| place(json!([text("t", "one\ntwo", json!({"h": h}))]), json!({})).1;
    // Room between lines may stick out: the letters of two lines need 50 + 40 px.
    assert_eq!(found(90.0), []);
    assert_eq!(codes(&found(80.0)), [("text-overflow", Some("t"))]);
}

#[test]
fn polish_override() {
    let logo = json!([{"id": "logo", "kind": "rect", "x": 160, "y": 34, "w": 10, "h": 10, "fill": "ink"}]);
    let film = film(json!({"main": logo}), json!([scene(json!({"overrides": {"logo": {"x": {"tall": 60}}}}))]));
    is_at(&placed(&film, WIDE, "a").0[0], [160.0, 34.0, 10.0, 10.0]);
    is_at(&placed(&film, "en-tall", "a").0[0], [60.0, 34.0, 10.0, 10.0]);
}

#[test]
fn template_kept() {
    let logo = json!([{"id": "logo", "kind": "rect", "x": 160, "y": 34, "w": 10, "h": 10, "fill": "orange", "opacity": 0.5}]);
    let placed = clean(logo.clone(), json!({"overrides": {"logo": {"x": 180}}}));
    is_at(&placed[0], [180.0, 34.0, 10.0, 10.0]);
    assert_eq!((placed[0].element.x, placed[0].element.opacity), (Some(180.0), Some(0.5)));
    assert_eq!(placed[0].element.fill.as_ref().map(hex), Some("#f89632"));

    let placed = clean(logo.clone(), json!({"overrides": {"logo": {"opacity": null}}}));
    assert_eq!(placed[0].element.opacity, None, "null takes the property away");
    assert!(clean(logo, json!({"overrides": {"logo": {"hidden": true}}})).is_empty());
}

#[test]
fn an_override_replaces_the_other_way_to_say_it() {
    let elements = json!([
        text("t", "fixed", json!({})),
        {"id": "box", "kind": "group", "row": {}, "children": [rule("a", 10.0), rule("b", 10.0)]},
    ]);
    let rest = json!({"fields": {"title": "from the field"}, "overrides": {"t": {"field": "title"}, "box": {"column": {}}}});
    let placed = clean(elements, rest);
    assert_eq!(lines(&placed[0]), ["from the field"]);
    is_at(get(&placed, "b"), [0.0, 3.0, 10.0, 3.0]);
}

#[test]
fn extra_element() {
    let elements = json!([
        rule("logo", 1.0),
        {"id": "card", "kind": "group", "x": 100, "children": [rule("dot", 1.0)]},
        {"id": "names", "kind": "repeat", "h": 10, "items": "scenes", "item": rule("name", 1.0)}]);
    let extras = json!([
        {"element": rule("top", 1.0)},
        {"after": "logo", "element": rule("one", 1.0)},
        {"after": "logo", "element": rule("two", 1.0)},
        {"after": "one", "element": rule("on-one", 1.0)},
        {"after": "dot", "element": {"id": "inside", "kind": "rect", "x": 5}},
        {"after": "name", "element": rule("on-names", 1.0)},
    ]);
    let placed = clean(elements.clone(), json!({"elements": extras, "overrides": {"two": {"w": 7}}}));
    assert_eq!(ids(&placed), ["logo", "one", "on-one", "two", "card", "names", "on-names", "top"]);
    assert_eq!(ids(&get(&placed, "card").children), ["dot", "inside"]);
    assert_eq!((get(&placed, "inside").rect.x, get(&placed, "two").rect.w), (105.0, 7.0));

    let lost = json!([
        {"after": "nope", "element": rule("lost", 1.0)},
        {"after": "right", "element": rule("left", 1.0)},
        {"after": "left", "element": rule("right", 1.0)}]);
    let (placed, found) = place(elements, json!({"elements": lost}));
    assert_eq!(ids(&placed)[3..], ["lost", "left", "right"], "shown on top");
    assert_eq!(codes(&found), [("unknown-reference", Some("lost")), ("unknown-reference", Some("left"))]);
    assert!(found[0].message.contains("\"nope\"") && found[1].message.contains("back to this element"), "{found:?}");
}

/// Five scenes, the middle three with layout `chapter`, whose layouts all show the bar of chapters.
fn chapters(bar: Value, overrides: Value) -> Project {
    let scenes: Vec<Value> = ["intro", "filter", "group", "save", "outro"]
        .iter()
        .map(|id| {
            let layout = if ["intro", "outro"].contains(id) { "card" } else { "chapter" };
            let changes = if *id == "group" { overrides.clone() } else { json!({}) };
            json!({"id": id, "layout": layout, "length": 2, "fields": {"label": id.to_uppercase()}, "overrides": changes})
        })
        .collect();
    film(json!({"chapter": [bar], "card": [bar]}), json!(scenes))
}

fn bar(rest: Value) -> Value {
    let mut bar = json!({
        "id": "chapters", "kind": "repeat", "x": 100, "y": 30, "w": 932, "h": 60, "gap": 16, "items": "scenes", "where": {"layout": "chapter"},
        "item": {"id": "chapter", "kind": "group", "children": [
            {"id": "label", "kind": "text", "field": "label", "style": "plain"},
            {"id": "track", "kind": "rect", "y": 50, "w": 10, "h": 6, "fill": "orange"}]},
        "states": {
            "before": {"chapter": {"opacity": 0.75}}, "current": {"label": {"color": "orange"}},
            "after": {"chapter": {"opacity": 0.5}, "track": {"hidden": true}}},
    });
    bar.as_object_mut().unwrap().extend(rest.as_object().unwrap().clone());
    bar
}

#[test]
fn repeat_scenes() {
    let film = chapters(bar(json!({})), json!({}));
    let opacities = |scene: &str| {
        let (placed, found) = placed(&film, WIDE, scene);
        assert_eq!(found, []);
        assert_eq!(ids(&placed[0].children), ["chapters/filter/chapter", "chapters/group/chapter", "chapters/save/chapter"]);
        for (i, item) in placed[0].children.iter().enumerate() {
            is_at(item, [100.0 + 316.0 * i as f32, 30.0, 300.0, 60.0]);
        }
        placed[0].children.iter().map(|item| item.element.opacity).collect::<Vec<_>>()
    };
    assert_eq!(opacities("group"), [Some(0.75), None, Some(0.5)]);
    assert_eq!(opacities("intro"), [Some(0.5); 3], "all of them come later");
    assert_eq!(opacities("outro"), [Some(0.75); 3], "all of them came before");

    let (placed, _) = placed(&film, WIDE, "group");
    is_at(get(&placed, "chapters/group/track"), [416.0, 80.0, 10.0, 6.0]);
    assert!(!all(&placed).iter().any(|p| p.id == "chapters/save/track"), "hidden after the current scene");
    let color = |id: &str| hex(&get(&placed, id).lines[0].spans[0].color).to_string();
    assert_eq!([color("chapters/filter/label"), color("chapters/group/label")], ["#050a27", "#f89632"]);
}

#[test]
fn repeat_in_a_column() {
    let film = chapters(bar(json!({"h": 212, "column": {}})), json!({}));
    let (placed, found) = placed(&film, WIDE, "group");
    assert_eq!(found, []);
    for (i, item) in placed[0].children.iter().enumerate() {
        is_at(item, [100.0, 30.0 + 76.0 * i as f32, 932.0, 60.0]);
    }
}

#[test]
fn repeat_fields() {
    let film = chapters(bar(json!({})), json!({}));
    let (placed, _) = placed(&film, WIDE, "group");
    let label = |scene: &str| lines(get(&placed, &format!("chapters/{scene}/label")));
    assert_eq!([label("filter"), label("group"), label("save")], [["FILTER"], ["GROUP"], ["SAVE"]]);
}

#[test]
fn repeat_over_rows() {
    let list = json!([{"id": "list", "kind": "repeat", "w": 900, "h": 60, "items": {"field": "games"},
        "item": {"id": "name", "kind": "text", "field": "name", "style": "plain"}}]);
    let rows = json!([{"name": "Chess"}, {"name": "Go"}, {"title": "Risk"}]);
    let (placed, found) = place(list.clone(), json!({"fields": {"games": rows, "name": "the scene's"}}));
    assert_eq!(ids(&placed[0].children), ["list/1/name", "list/2/name"]);
    assert_eq!(lines(get(&placed, "list/2/name")), ["Go"]);
    is_at(get(&placed, "list/2/name"), [450.0, 0.0, 450.0, 50.0]);
    assert_eq!(codes(&found), [("field-missing", Some("list/3/name"))], "a row has only its own fields");

    let (placed, found) = place(list, json!({"fields": {"games": "Chess"}}));
    assert!(placed[0].children.is_empty());
    assert_eq!(codes(&found), [("unknown-reference", Some("list"))]);
}

#[test]
fn the_scene_has_the_last_word() {
    let overrides = json!({"chapter": {"opacity": 0.9}, "label": {"y": 4}, "chapters/save/label": {"y": 9, "color": "#ffffff"}});
    let (placed, found) = placed(&chapters(bar(json!({})), overrides), WIDE, "group");
    assert_eq!(found, []);
    let opacities: Vec<_> = placed[0].children.iter().map(|item| item.element.opacity).collect();
    assert_eq!(opacities, [Some(0.9); 3], "over the states");
    let y = |scene: &str| get(&placed, &format!("chapters/{scene}/label")).rect.y;
    assert_eq!([y("filter"), y("group"), y("save")], [34.0, 34.0, 39.0], "a path is for one item");
    assert_eq!(hex(&get(&placed, "chapters/save/label").lines[0].spans[0].color), "#ffffff");
}

#[test]
fn mixed_text() {
    let content = json!([{"field": "word"}, {"text": ".", "color": "orange"}]);
    let element = |w: f32| json!([{"id": "t", "kind": "text", "style": "plain", "w": w, "content": content}]);
    let placed = clean(element(900.0), json!({"fields": {"word": "Save"}}));
    let [line] = placed[0].lines.as_slice() else { panic!("{:?}", lines(&placed[0])) };
    let spans: Vec<_> = line.spans.iter().map(|span| (span.text.as_str(), hex(&span.color))).collect();
    assert_eq!(spans, [("Save", "#050a27"), (".", "#f89632")]);
    assert_eq!(line.w, width(40.0, 0.0, "Save."));

    let content = json!([{"text": "one two"}, {"text": "three four", "color": "orange"}]);
    let placed = clean(
        json!([{"id": "t", "kind": "text", "style": "plain", "w": width(40.0, 0.0, "twothree") + 1.0, "content": content}]),
        json!({}),
    );
    assert_eq!(lines(&placed[0]), ["one", "twothree", "four"], "a word goes on over two runs, and a run breaks inside");
    assert_eq!(placed[0].lines[1].spans.len(), 2);
}

#[test]
fn upper_case() {
    let element = json!([{"id": "t", "kind": "text", "style": "loud", "w": "hug", "content": [{"text": "zażółć"}]}]);
    let placed = clean(element, json!({}));
    assert_eq!(lines(&placed[0]), ["ZAŻÓŁĆ"]);
    assert_eq!(placed[0].rect.w, width(40.0, 0.0, "ZAŻÓŁĆ"));
}

#[test]
fn clip_boxes_are_even() {
    let clip = json!([{"id": "screen", "kind": "clip", "x": 159.2, "y": 127, "w": 1601.3, "h": 899}]);
    is_at(&clean(clip, json!({}))[0], [160.0, 128.0, 1600.0, 898.0]);
}

#[test]
fn unknown_names_are_reported() {
    let elements = json!([
        text("style", "x", json!({"style": "nope"})),
        text("font", "x", json!({"style": "lost"})),
        {"id": "field", "kind": "text", "style": "plain", "field": "nope"},
        {"id": "picture", "kind": "image", "w": 10, "h": 10, "field": "nope"},
        text("color", "x", json!({"color": "nope"})),
        {"id": "box", "kind": "rect", "w": 10, "h": 10, "fill": "nope", "stroke": {"width": 1, "color": "none"}},
        {"id": "photo", "kind": "image", "w": 10, "h": 10, "field": "photo"},
        {"id": "bare", "kind": "text", "style": "plain"},
    ]);
    let (placed, found) = place(elements, json!({"fields": {"photo": "assets/a.png"}}));
    assert_eq!(ids(&placed), ["color", "box", "photo"]);
    assert_eq!(hex(&get(&placed, "color").lines[0].spans[0].color), "#ff00ff");
    let shown = &get(&placed, "box").element;
    assert_eq!([hex(shown.fill.as_ref().unwrap()), &shown.stroke.as_ref().unwrap().color], ["#ff00ff"; 2]);
    assert_eq!(get(&placed, "photo").element.src.as_deref(), Some("assets/a.png"));
    let mut unknown = ["style", "font", "field", "picture", "color", "box", "box"].map(|id| ("unknown-reference", Some(id)));
    // The scene may leave out what a layout can show.
    (unknown[2].0, unknown[3].0) = ("field-missing", "field-missing");
    assert_eq!(codes(&found)[..7], unknown);
    assert_eq!(codes(&found)[7..], [("invalid-value", Some("bare"))]);
    assert!(found
        .iter()
        .all(|f| (f.severity == Severity::Error || f.code == "field-missing") && f.fix.is_some() && f.scene.as_deref() == Some("a")));

    let film = film(json!({"main": []}), json!([scene(json!({"layout": "nope"}))]));
    let (placed, found) = self::placed(&film, WIDE, "a");
    assert!(placed.is_empty());
    assert_eq!(codes(&found), [("unknown-reference", None)]);
}

#[test]
fn letters_the_font_lacks() {
    let (placed, found) = place(json!([text("t", "Go 漢 go 字漢", json!({}))]), json!({}));
    assert_eq!(lines(&placed[0]), ["Go 漢 go 字漢"]);
    assert_eq!(codes(&found), [("missing-glyph", Some("t"))]);
    assert_eq!(found[0].severity, Severity::Error);
    assert!(found[0].message.contains("漢字") && found[0].message.contains("jost"), "{}", found[0].message);
    let (_, found) = place(json!([text("t", "a\u{1}b", json!({}))]), json!({}));
    assert!(codes(&found) == [("missing-glyph", Some("t"))] && found[0].message.contains("u{1}"), "{found:?}");
    let fine = "Zażółć\u{a0}gęślą z\u{307}\tone\ntwo";
    assert_eq!(place(json!([text("t", fine, json!({}))]), json!({})).1, []);
}

/// Speech of one letter per 0.1 s.
fn spoken(text: &str) -> BTreeMap<String, Spoken> {
    let count = text.chars().count();
    let times = |from: usize| (from..from + count).map(|i| i as f64 / 10.0).collect();
    let spoken = Spoken {
        audio: Some("a.mp3".into()),
        from: 0.0,
        seconds: count as f64 / 10.0,
        text: text.into(),
        starts: times(0),
        ends: times(1),
        is_guessed: false,
    };
    BTreeMap::from([("a".to_string(), spoken)])
}

#[test]
fn captions_from_the_voice() {
    let captions = json!([{"id": "captions", "kind": "captions", "x": 100, "y": 900, "w": 800, "h": 100, "style": "plain",
        "align": "center", "valign": "bottom", "max_chars": 12, "opacity": 0.5, "motion": [{"id": "m", "tracks": {"y": [[0, 5], [1, 0]]}}]}]);
    let rest = json!({"voice": {"src": "a.mp3", "lead": 0.9}});
    let film = film(json!({"main": captions}), json!([scene(rest)]));
    let (placed, found) = placed_with(&film, WIDE, "a", &spoken("Add a filter. Say UK."));
    assert_eq!(found, []);
    let [captions] = placed.as_slice() else { panic!("{:?}", ids(&placed)) };
    assert_eq!(ids(&captions.children), ["captions/1", "captions/2", "captions/3"]);
    let times: Vec<_> = captions.children.iter().map(|c| c.item.unwrap()).collect();
    assert_eq!(captions.children.iter().map(|c| lines(c).join("|")).collect::<Vec<_>>(), ["Add a", "filter.", "Say UK."]);
    let near = |(start, end): (f64, f64), want: (f64, f64)| (start - want.0).abs() < 1e-9 && (end - want.1).abs() < 1e-9;
    assert!(near(times[0], (0.9, 1.4)) && near(times[2], (2.3, 3.0)), "voice times plus the lead: {times:?}");

    let line = &captions.children[0].lines[0];
    assert!((line.x + line.w / 2.0 - 500.0).abs() < 0.001 && line.y == 950.0, "{} {}", line.x, line.y);
    // The look and the motion belong to every caption, not to the box around them as well.
    assert_eq!((captions.element.opacity, captions.element.motion.len()), (None, 0));
    assert_eq!((captions.children[0].element.opacity, captions.children[0].element.motion.len()), (Some(0.5), 1));
    assert_eq!(self::placed(&film, WIDE, "a").0[0].children.len(), 0, "without a voice there is nothing to show");
}

#[test]
fn captions_by_hand_in_an_item() {
    let item = json!({"id": "pill", "kind": "rect", "fill": "ink", "w": "hug", "h": "hug", "column": {"pad": 10}, "children": [
        {"id": "words", "kind": "text", "style": "plain", "field": "caption"}, {"id": "who", "kind": "text", "style": "plain", "field": "who"}]});
    let captions = json!([{"id": "captions", "kind": "captions", "opacity": 0.5, "item": item}]);
    let rest = json!({"voice": {"src": "a.mp3", "captions": ["Add a", "filter!"]}, "fields": {"who": "Ann"},
        "overrides": {"captions/2/pill": {"x": 30}}});
    let film = film(json!({"main": captions}), json!([scene(rest)]));
    let (placed, found) = placed_with(&film, WIDE, "a", &spoken("Add a filter."));
    assert_eq!(found, []);
    assert_eq!(ids(&placed[0].children), ["captions/1/pill", "captions/2/pill"]);
    assert_eq!(placed[0].element.opacity, Some(0.5));
    assert_eq!(lines(get(&placed, "captions/2/words")), ["filter!"]);
    assert_eq!(lines(get(&placed, "captions/2/who")), ["Ann"]);
    assert_eq!(get(&placed, "captions/2/pill").rect.x, 30.0);
    assert_eq!(get(&placed, "captions/1/pill").item, Some((0.5, 1.0)));
    assert_eq!(get(&placed, "captions/1/words").item, None, "the time is on the caption's outermost element");
}

#[test]
fn fill_takes_the_rest_of_the_box() {
    let elements = json!([
        {"id": "ground", "kind": "rect", "w": "fill", "h": "fill", "fill": "ink"},
        {"id": "card", "kind": "group", "x": 100, "y": 50, "w": 500, "h": 300, "children": [
            {"id": "inset", "kind": "rect", "x": 20, "y": 30, "w": "fill", "h": 10, "fill": "ink"},
            text("words", "Hello", json!({"y": 40, "w": "fill", "h": "fill", "align": "right", "valign": "bottom"}))]},
    ]);
    let film = film(json!({"main": elements}), json!([scene(json!({}))]));
    for (output, size) in [(WIDE, [1920.0, 1080.0]), ("en-tall", [1080.0, 1920.0])] {
        let (placed, found) = placed(&film, output, "a");
        assert_eq!(found, []);
        let ground = get(&placed, "ground").rect;
        assert_eq!([ground.x, ground.y, ground.w, ground.h], [0.0, 0.0, size[0], size[1]]);
        is_at(get(&placed, "inset"), [120.0, 80.0, 480.0, 10.0]);
        is_at(get(&placed, "words"), [100.0, 90.0, 500.0, 260.0]);
        let line = &get(&placed, "words").lines[0];
        near([line.x + line.w, line.y + line.h], [600.0, 350.0], "line");
    }
}

#[test]
fn fill_in_a_row() {
    let row = |w: f32, children: Value| json!([{"id": "row", "kind": "group", "w": w, "h": 100, "row": {"gap": 10, "pad": [5, 20]}, "children": children}]);
    let bar = |id: &str, h: Value| json!({"id": id, "kind": "rect", "w": "fill", "h": h, "fill": "ink"});
    let placed = clean(row(501.0, json!([bar("a", json!(8)), rule("fixed", 100.0), bar("b", json!("fill"))])), json!({}));
    is_at(get(&placed, "a"), [20.0, 5.0, 170.5, 8.0]);
    is_at(get(&placed, "fixed"), [200.5, 5.0, 100.0, 3.0]);
    is_at(get(&placed, "b"), [310.5, 5.0, 170.5, 90.0]);

    let placed = clean(row(500.0, json!([bar("a", json!(8)), text("t", "Hello", json!({}))])), json!({}));
    let w = width(40.0, 0.0, "Hello");
    is_at(get(&placed, "a"), [20.0, 5.0, 450.0 - w, 8.0]);
    let placed = clean(row(100.0, json!([bar("a", json!(8)), rule("fixed", 300.0)])), json!({}));
    assert_eq!(get(&placed, "a").rect.w, 0.0, "never below 0");
}

#[test]
fn fill_in_a_box_as_large_as_its_content() {
    let hug = |rest: Value| {
        let mut hug = json!({"id": "box", "kind": "group", "w": "hug", "h": "hug", "children": [
            {"id": "line", "kind": "rect", "w": "fill", "h": 4, "fill": "ink"}, rule("short", 50.0), rule("long", 90.0)]});
        hug.as_object_mut().unwrap().extend(rest.as_object().unwrap().clone());
        place(json!([hug]), json!({}))
    };
    for (stack, w, whole) in [(json!({"column": {}}), 90.0, 90.0), (json!({"row": {}}), 0.0, 140.0), (json!({}), 90.0, 90.0)] {
        let (placed, found) = hug(stack);
        assert_eq!((get(&placed, "line").rect.w, get(&placed, "box").rect.w), (w, whole));
        assert_eq!(codes(&found), [("invalid-value", Some("line"))]);
        assert!(found[0].message.contains("fill") && found[0].message.contains("width") && found[0].fix.is_some(), "{found:?}");
    }
}

/// The captions "Hi." and "This one is much longer." in these elements, by the id of what is looked at.
fn two_captions(elements: Value) -> Vec<Placed> {
    let rest = json!({"voice": {"src": "a.mp3", "captions": ["Hi.", "This one is much longer."]}});
    let film = film(json!({"main": elements}), json!([scene(rest)]));
    let (placed, found) = placed_with(&film, WIDE, "a", &spoken("Hi. This one is much longer."));
    assert_eq!(found, []);
    placed
}

/// Captions are never seen together, so each stands where it would without the others.
#[test]
fn captions_of_different_widths() {
    let widths = ["Hi.", "This one is much longer."].map(|text| width(40.0, 0.0, text));
    let captions = |rest: Value| {
        let mut captions = json!({"id": "cap", "kind": "captions", "style": "plain"});
        captions.as_object_mut().unwrap().extend(rest.as_object().unwrap().clone());
        captions
    };
    let column = |align: &str, children: Value| json!([{"id": "col", "kind": "group", "column": {"align": align}, "children": children}]);
    let group = |id: &str, rest: Value, child: Value| {
        let mut group = json!({"id": id, "kind": "group", "children": [child]});
        group.as_object_mut().unwrap().extend(rest.as_object().unwrap().clone());
        group
    };
    // Where the left edge of the line is, for captions of these widths.
    let left = |elements: Value| {
        let placed = two_captions(elements);
        ["cap/1", "cap/2"].map(|id| {
            let line = &get(&placed, id).lines[0];
            assert!((get(&placed, id).rect.x - line.x).abs() < 0.001, "the box is as wide as the line");
            line.x
        })
    };
    let centred = widths.map(|w| 960.0 - w / 2.0);
    for own in [json!({}), json!({"w": "hug"}), json!({"align": "center"})] {
        near(left(column("center", json!([captions(own)]))), centred, "in a centred column");
    }
    near(left(column("end", json!([captions(json!({}))]))), widths.map(|w| 1920.0 - w), "at the end");
    near(left(column("center", json!([rule("title", 1500.0), captions(json!({}))]))), centred, "below something else");
    // Groups with nothing else in them are as large as the caption of the moment.
    let inner = group("inner", json!({"column": {}}), captions(json!({})));
    let outer = group("outer", json!({"w": "hug", "x": 7}), inner);
    near(left(column("center", json!([outer]))), centred, "in groups");
    // A box that is seen, or shared, has one size for all.
    let pill = json!([{"id": "pill", "kind": "rect", "fill": "ink", "w": "hug", "h": "hug", "x": 100,
        "column": {"pad": [0, 40], "align": "center"}, "children": [captions(json!({}))]}]);
    near(left(pill), [140.0 + (widths[1] - widths[0]) / 2.0, 140.0], "in a pill at the left");
    let shared = json!([{"id": "all", "kind": "group", "column": {}, "children": [rule("title", 5.0), captions(json!({}))]}]);
    near(left(column("center", shared)), [centred[1]; 2], "left with the title");
    // Without a row or column, or in one that starts at the left, the captions' own `align` decides.
    let alone = |align: &str| left(json!([captions(json!({"x": 10, "w": "hug", "align": align}))]));
    near(alone("left"), [10.0; 2], "left");
    near(alone("center"), [10.0 + (widths[1] - widths[0]) / 2.0, 10.0], "center");
    near(alone("right"), [10.0 + widths[1] - widths[0], 10.0], "right");
}

#[test]
fn caption_pills_of_different_sizes() {
    let item = json!({"id": "pill", "kind": "rect", "fill": "ink", "w": "hug", "h": "hug", "column": {"pad": [10, 40]}, "children": [
        {"id": "words", "kind": "text", "style": "plain", "field": "caption", "w": 300}]});
    let elements = json!([{"id": "col", "kind": "group", "h": 1000, "column": {"align": "center", "justify": "end"}, "children": [
        {"id": "cap", "kind": "captions", "item": item}]}]);
    let placed = two_captions(elements.clone());
    // One line of 50 px and two of them, both ending at the bottom.
    is_at(get(&placed, "cap/1/pill"), [770.0, 930.0, 380.0, 70.0]);
    is_at(get(&placed, "cap/2/pill"), [770.0, 880.0, 380.0, 120.0]);
    let mut narrow = elements;
    narrow[0]["children"][0]["item"]["children"][0]["w"] = Value::Null;
    let placed = two_captions(narrow);
    for (i, text) in ["Hi.", "This one is much longer."].iter().enumerate() {
        let x = 960.0 - (width(40.0, 0.0, text) + 80.0) / 2.0;
        let line = &get(&placed, &format!("cap/{}/words", i + 1)).lines[0];
        near([line.x, get(&placed, &format!("cap/{}/pill", i + 1)).rect.x], [x + 40.0, x.round()], text);
    }
}

/// The numbers of `captionsOf` and `chapterItem` in `export-linkedin.mjs`, with the fixture font.
#[test]
fn linkedin_pill_and_chapters() {
    let logo_w = 132.0 / 25.0 * 36.0;
    let li_x = 160.0 + logo_w + 56.0;
    let track = |fill: &str| json!({"kind": "rect", "w": "fill", "h": 6, "fill": fill});
    let with_id = |id: &str, mut element: Value| {
        element["id"] = json!(id);
        element
    };
    let bar = json!({"id": "chapters", "kind": "repeat", "x": li_x, "y": 31, "w": 1760.0 - li_x, "h": 42, "gap": 16, "items": "scenes",
        "where": {"layout": "chapter"}, "item": {"id": "chapter", "kind": "group", "children": [
            {"id": "label", "kind": "text", "h": 28, "field": "label", "style": "chapter"},
            {"id": "tracks", "kind": "group", "y": 36, "h": 6, "clip": 3, "children": [
                with_id("rest", track("#050a2724")), with_id("done", track("orange"))]}]}});
    let captions = json!({"id": "captions", "kind": "captions", "y": 943, "h": 93, "item": {"id": "line", "kind": "group",
        "row": {"justify": "center"}, "children": [{"id": "pill", "kind": "rect", "w": "hug", "h": 93, "fill": "ink", "radius": 18,
            "column": {"pad": [16, 40]}, "children": [{"id": "words", "kind": "text", "field": "caption", "style": "caption"}]}]}});
    let mut film = film(json!({"chapter": [bar, captions]}), json!([]));
    film.template["tokens"]["text"]["chapter"] = json!({"font": "jost", "size": 28, "line_height": 1, "color": "ink"});
    film.template["tokens"]["text"]["caption"] = json!({"font": "jost", "size": 46, "line_height": 57.0 / 46.0, "color": "#ffffff"});
    let texts = ["Until now,", "a dashboard showed one domain at a time.", "Not anymore."];
    let mut placed = Vec::new();
    for count in [6, 5] {
        let chapter = |i: usize| json!({"id": format!("c{i}"), "layout": "chapter", "length": 2, "fields": {"label": "Filter"}});
        film.script["scenes"] = (0..count).map(chapter).collect();
        film.script["scenes"][1]["voice"] = json!({"src": "a.mp3"});
        let voice = spoken(&texts.join(" ")).remove("a").unwrap();
        let found;
        (placed, found) = placed_with(&film, WIDE, "c1", &BTreeMap::from([("c1".to_string(), voice)]));
        assert_eq!(found, []);

        let li_w = (1760.0 - li_x - 16.0 * (count - 1) as f32) / count as f32;
        assert!(count == 6 || (li_w - 257.984).abs() < 0.001, "{li_w}");
        for i in 0..count {
            let x = li_x + i as f32 * (li_w + 16.0);
            let part = |name: &str| get(&placed, &format!("chapters/c{i}/{name}"));
            is_at(part("label"), [x, 31.0, li_w, 28.0]);
            let line = &part("label").lines[0];
            near([line.x, line.y, line.h], [x, 31.0, 28.0], "label");
            ["tracks", "rest", "done"].iter().for_each(|name| is_at(part(name), [x, 67.0, li_w, 6.0]));
        }
    }
    assert_eq!(get(&placed, "captions").children.len(), 3);
    for (i, text) in texts.iter().enumerate() {
        let w = width(46.0, 0.0, text);
        let x = 960.0 - (w + 80.0) / 2.0;
        let left = x.round();
        is_at(get(&placed, &format!("captions/{}/pill", i + 1)), [left, 943.0, (x + w + 80.0).round() - left, 93.0]);
        let line = &get(&placed, &format!("captions/{}/words", i + 1)).lines[0];
        near([line.x, line.y, line.w, line.h], [x + 40.0, 959.0, w, 57.0], text);
    }
}

#[test]
fn numbers_out_of_range_do_not_panic() {
    for (size, line_height) in [(0.0, 1.0), (-5.0, 1.0), (1e30, 1e30), (1e-30, -1.0)] {
        let mut film = film(
            json!({"main": [
                {"id": "row", "kind": "rect", "w": "hug", "h": -5, "row": {"gap": -1e38, "pad": 1e38, "justify": "end"}, "children": [
                    text("a", "one two\u{200b}\u{200d}\u{ad}\u{fe0f}", json!({"style": "odd", "max_lines": 0})), text("b", "x", json!({"w": -3e38, "align": "right"}))]},
                {"id": "clip", "kind": "clip", "x": 3e38, "w": 3e38, "h": 1},
                {"id": "names", "kind": "repeat", "gap": 3e38, "w": 1, "items": "scenes", "item": text("name", "x", json!({"y": 1e38}))},
            ]}),
            json!([scene(json!({}))]),
        );
        film.template["tokens"]["text"]["odd"] = json!({"font": "jost", "size": size, "line_height": line_height, "color": "ink"});
        assert_eq!(placed(&film, WIDE, "a").0.len(), 3);
    }
}
