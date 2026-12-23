//! The AI corpus (#261, #262) replayed: every level's cases hold, the
//! requests are the ones recorded, and every recorded answer of the model
//! is what its case wants. `crate::evaluation` says how a case is judged.

use std::path::{Path, PathBuf};

use crate::evaluation::{Corpus, Expected, language};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-data/ai")
}

fn levels() -> Vec<Corpus> {
    let levels = Corpus::levels(&root()).unwrap();
    assert!(!levels.is_empty());
    levels
}

/// L3 is what #282 says: at least 40 briefs and revisions of floor plans,
/// in both languages, refusals among them.
#[test]
fn l3_asks_for_floor_plans_and_their_revisions() {
    let l3 = Corpus::read(&root().join("l3")).unwrap();
    assert!(l3.cases.len() >= 40, "{} cases", l3.cases.len());
    for language in ["en", "pt"] {
        assert!(
            l3.cases.iter().filter(|c| c.language == language).count() >= 20,
            "{language}"
        );
    }
    assert!(l3.cases.iter().any(|c| c.previous.is_some()));
    assert!(
        l3.cases
            .iter()
            .any(|c| matches!(c.expected, Expected::Refused(_)))
    );
}

/// L2 is what #274 says: at least 40 requests for parts, placements,
/// constraints, and parametric edits, in both languages, refusals the
/// solver explains among them.
#[test]
fn l2_asks_for_parts_and_parametric_edits() {
    let l2 = Corpus::read(&root().join("l2")).unwrap();
    assert!(l2.cases.len() >= 40, "{} cases", l2.cases.len());
    for language in ["en", "pt"] {
        assert!(
            l2.cases.iter().filter(|c| c.language == language).count() >= 20,
            "{language}"
        );
    }
    assert!(
        l2.cases
            .iter()
            .any(|c| matches!(c.expected, Expected::Refused(_)))
    );
}

/// L7 is what #530 says: drawings from images, sketches and scans, in both
/// languages, among them images with no size, one asked for without the
/// image under it, and a revision whose image is not sent again.
#[test]
fn l7_asks_for_drawings_from_images() {
    let l7 = Corpus::read(&root().join("l7")).unwrap();
    for language in ["en", "pt"] {
        assert!(
            l7.cases.iter().filter(|c| c.language == language).count() >= 10,
            "{language}"
        );
    }
    assert!(l7.cases.iter().all(|c| c.image.is_some()));
    assert!(
        l7.cases
            .iter()
            .any(|c| matches!(c.expected, Expected::Asks(_)))
    );
    let held = l7
        .cases
        .iter()
        .find(|c| c.image.as_ref().is_some_and(|image| !image.sent))
        .expect("a revision");
    assert!(held.previous.is_some());
    assert!(crate::evaluation::request(held).get("image").is_none());
    // What is sent names the image, its size, and none of its bytes.
    let sketch = l7.cases.iter().find(|c| c.name == "plate-en").unwrap();
    assert_eq!(
        crate::evaluation::request(sketch)["image"],
        serde_json::json!({"media_type": "image/jpeg", "width": 2048, "height": 1536, "file": "sketch-plate.jpg"})
    );
}

/// L1 is what #261 says: at least 50 requests, in both languages, with
/// requests the operations cannot do and refusals among them; and no case
/// is wrong itself.
#[test]
fn every_case_expects_one_drawing_or_a_refusal() {
    let l1 = Corpus::read(&root().join("l1")).unwrap();
    assert!(l1.cases.len() >= 50, "{} cases", l1.cases.len());
    for language in ["en", "pt"] {
        assert!(
            l1.cases.iter().filter(|c| c.language == language).count() >= 25,
            "{language}"
        );
    }
    assert!(
        l1.cases
            .iter()
            .any(|c| matches!(c.expected, Expected::Nothing))
    );
    assert!(
        l1.cases
            .iter()
            .any(|c| matches!(c.expected, Expected::Refused(_)))
    );
    for level in levels() {
        let faults = level.faults();
        assert!(faults.is_empty(), "{}: {}", level.level, faults.join("\n"));
    }
}

/// What the recorder asks the model: generated from the cases, so a change
/// to what the app sends shows here and in a re-recording.
#[test]
fn the_requests_are_the_recorded_ones() {
    for level in levels() {
        let generated = level.requests();
        let path = root().join(&level.level).join("requests.jsonl");
        if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
            std::fs::write(&path, &generated).unwrap();
        }
        let recorded = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(
            generated == recorded,
            "{}: the requests changed: write them with UPDATE_SNAPSHOTS=1, then record the model's answers again",
            level.level
        );
    }
}

#[test]
fn the_language_of_a_reply_is_told_by_its_common_words() {
    assert_eq!(
        language("I’ll draw a circle with radius 25 centred at (100, 100)."),
        "en"
    );
    assert_eq!(
        language("Vou desenhar um círculo de raio 25 com centro em 100,100."),
        "pt"
    );
    assert_eq!(
        language(
            "A proposta criará uma linha de [0, 0] até [150, 50] mm. Nada será feito até você aceitá-la."
        ),
        "pt"
    );
    assert_eq!(
        language("Extendí la línea horizontal hasta que se encuentre con la línea vertical."),
        "es"
    );
    assert_eq!(
        language("Создам сетку из 12 окружностей радиусом 5 мм."),
        "other"
    );
    // Words Spanish shares — "que" — do not outweigh Portuguese's own (the
    // live run of 2026-10-25).
    assert_eq!(
        language(
            "As duas linhas têm outras relações definidas no desenho que impedem que fiquem perpendiculares ao mesmo tempo. Ajuste essas relações conflitantes e tente deixá-las perpendiculares novamente."
        ),
        "pt"
    );
    // A diameter's sign is a drafter's, in any language.
    assert_eq!(
        language("I’ll create six Ø10 holes on a 100 mm pitch circle."),
        "en"
    );
    assert_eq!(
        language("A proposta cria seis furos de Ø10 num círculo primitivo de 100 mm."),
        "pt"
    );
}

/// Every recorded answer makes the expected drawing, proposes nothing where
/// nothing can be done, and is refused — and explained — where the engine
/// refuses, in the request's language.
#[test]
fn the_recorded_answers_make_the_expected_drawings() {
    for level in levels() {
        let path = root().join(&level.level).join("recordings.jsonl");
        let score = level.score(&std::fs::read_to_string(path).unwrap());
        let misses: Vec<String> = score
            .misses()
            .map(|r| format!("{}: {}", r.name, r.miss.as_deref().unwrap_or("")))
            .collect();
        assert!(misses.is_empty(), "{}", misses.join("\n"));
        assert!(score.tokens().input > 0);
    }
}

/// A model that does worse than the baseline is a regression when a
/// language's rate falls by more than the tolerance; one stray miss in
/// thirty-six is not.
#[test]
fn a_regression_is_a_language_falling_below_the_baseline() {
    let l1 = Corpus::read(&root().join("l1")).unwrap();
    let recorded = std::fs::read_to_string(root().join("l1/recordings.jsonl")).unwrap();
    let baseline = l1.score(&recorded);
    assert!(baseline.regressions(&baseline).is_empty());
    let mut worse = baseline.clone();
    let missed = |score: &mut crate::evaluation::Score, name: &str| {
        let result = score.results.iter_mut().find(|r| r.name == name).unwrap();
        result.miss = Some("made something else".to_owned());
    };
    missed(&mut worse, "circle-pt");
    assert!(worse.regressions(&baseline).is_empty(), "one miss in 36");
    missed(&mut worse, "line-pt");
    missed(&mut worse, "rectangle-pt");
    let regressions = worse.regressions(&baseline);
    assert_eq!(regressions.len(), 1);
    assert_eq!(regressions[0].0, "pt");
    // Three missed of every case the level has.
    assert_eq!(worse.passed(), l1.cases.len() - 3);
    assert_eq!(worse.to_json()["misses"].as_array().unwrap().len(), 3);
    // Nothing recorded at all is every case missed.
    assert_eq!(l1.score("").passed(), 0);
}

/// A request for options (AI service #10) is judged option by option:
/// as many as the case allows, each one wanted, no two drawing the same;
/// and a request that asked for none gets none.
#[test]
fn options_are_judged_each_and_must_differ() {
    let cases = r#"{"name": "o", "lang": "en", "prompt": "Three options for a circle at the origin: radius 10, 20, or 30", "options": 3, "expected": [[{"op": "circle", "center": [0, 0], "radius": 10}], [{"op": "circle", "center": [0, 0], "radius": 20}], [{"op": "circle", "center": [0, 0], "radius": 30}]]}
{"name": "one", "lang": "en", "prompt": "A circle of radius 10 at the origin", "expected": [[{"op": "circle", "center": [0, 0], "radius": 10}]]}"#;
    let corpus = Corpus {
        level: "test".to_owned(),
        cases: Corpus::parse(cases).unwrap(),
    };
    assert!(corpus.faults().is_empty(), "{:?}", corpus.faults());
    let circle = |radius: u32| serde_json::json!({"version": cad_intent::VERSION, "operations": [{"op": "circle", "center": [0, 0], "radius": radius}]});
    let recording = |name: &str, intent: serde_json::Value, alternatives: serde_json::Value| {
        let case = corpus.cases.iter().find(|case| case.name == name).unwrap();
        let content = serde_json::json!({"reply": "Here they are.", "intent": intent, "alternatives": alternatives});
        serde_json::json!({"name": name, "request": crate::evaluation::request(case),
            "raw": [{"content": content.to_string(), "usage": {"input": 1, "cached_input": 0, "output": 1}}]})
        .to_string()
    };
    let miss = |lines: &[String], name: &str| {
        let score = corpus.score(&lines.join("\n"));
        score
            .results
            .iter()
            .find(|r| r.name == name)
            .unwrap()
            .miss
            .clone()
    };
    let one = recording("one", circle(10), serde_json::Value::Null);
    let three = recording("o", circle(20), serde_json::json!([circle(10), circle(30)]));
    assert_eq!(miss(&[three, one.clone()], "o"), None);
    let two = recording("o", circle(20), serde_json::json!([circle(10)]));
    assert_eq!(miss(&[two], "o").unwrap(), "2 options, not 3 to 3");
    let twice = recording("o", circle(20), serde_json::json!([circle(10), circle(20)]));
    assert_eq!(
        miss(&[twice], "o").unwrap(),
        "option 3 draws the same as another"
    );
    let unwanted = recording("o", circle(20), serde_json::json!([circle(10), circle(40)]));
    assert!(
        miss(&[unwanted], "o")
            .unwrap()
            .starts_with("option 3: made")
    );
    assert_eq!(miss(std::slice::from_ref(&one), "one"), None);
    // The answer that stands is the last valid one: a correction that came
    // back invalid leaves the answer before it.
    let mut corrected: serde_json::Value = serde_json::from_str(&one).unwrap();
    let invalid = serde_json::json!({"reply": "Here it is.", "intent": {"version": cad_intent::VERSION,
        "operations": [{"op": "circle", "center": [0, 0], "radius": -1}]}});
    corrected["raw"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({"content": invalid.to_string(), "usage": {"input": 1, "cached_input": 0, "output": 1}}));
    assert_eq!(miss(&[corrected.to_string()], "one"), None);
    corrected["raw"].as_array_mut().unwrap().remove(0);
    assert!(
        miss(&[corrected.to_string()], "one")
            .unwrap()
            .starts_with("invalid document"),
        "{:?}",
        miss(&[corrected.to_string()], "one")
    );
    let unasked = recording("one", circle(10), serde_json::json!([circle(20)]));
    assert_eq!(
        miss(&[unasked], "one").unwrap(),
        "offered 2 options, none asked for"
    );
    // A case that wants options says how many: from two.
    assert!(
        Corpus::parse(
            r#"{"name": "x", "lang": "en", "prompt": "p", "options": 1, "expected": "nothing"}"#
        )
        .is_err()
    );
}

/// The nightly asks a miss again and appends the answer (AI service #15):
/// a case recorded more than once passes on any ask, said with what the
/// asks before it came to; one that missed on every ask misses with the
/// last one's reason; every ask's tokens are spent. One stray miss among
/// a level's few sheets is not a regression; a case that misses every
/// time is.
#[test]
fn a_case_asked_again_passes_on_any_ask() {
    let corpus = Corpus {
        level: "test".to_owned(),
        cases: Corpus::parse(
            r#"{"name": "one", "lang": "en", "prompt": "A circle of radius 10 at the origin", "expected": [[{"op": "circle", "center": [0, 0], "radius": 10}]]}
{"name": "two", "lang": "en", "prompt": "A circle of radius 20 at the origin", "expected": [[{"op": "circle", "center": [0, 0], "radius": 20}]]}"#,
        )
        .unwrap(),
    };
    let recording = |name: &str, radius: u32| {
        let case = corpus.cases.iter().find(|case| case.name == name).unwrap();
        let intent = serde_json::json!({"version": cad_intent::VERSION, "operations": [{"op": "circle", "center": [0, 0], "radius": radius}]});
        let content = serde_json::json!({"reply": "Here it is.", "intent": intent});
        serde_json::json!({"name": name, "request": crate::evaluation::request(case),
            "raw": [{"content": content.to_string(), "usage": {"input": 10, "cached_input": 0, "output": 1}}]})
        .to_string()
    };
    let result = |score: &crate::evaluation::Score, name: &str| {
        score
            .results
            .iter()
            .find(|r| r.name == name)
            .unwrap()
            .clone()
    };
    let lines = [
        recording("one", 11),
        recording("two", 21),
        recording("one", 10),
        recording("two", 22),
        recording("two", 23),
    ];
    let score = corpus.score(&lines.join("\n"));
    let one = result(&score, "one");
    assert_eq!((one.miss.as_deref(), one.asks()), (None, 2));
    assert!(one.earlier[0].starts_with("made"), "{:?}", one.earlier);
    assert_eq!(one.tokens.input, 20);
    let two = result(&score, "two");
    assert_eq!(two.asks(), 3);
    assert!(two.miss.as_deref().unwrap().contains("radius 23.00"));
    assert!(two.earlier[0].contains("radius 21.00"));
    assert_eq!(two.tokens.input, 30);
    assert_eq!(score.passed(), 1);
    let again: Vec<&str> = score.passed_again().map(|r| r.name.as_str()).collect();
    assert_eq!(again, ["one"]);
    let json = score.to_json();
    assert_eq!(json["passed_again"][0]["ask"], 2);
    assert_eq!(json["misses"][0]["asks"], 3);
    // Asked once, a case is judged as it always was.
    let once = corpus.score(&recording("one", 10));
    assert_eq!(result(&once, "one").asks(), 1);
    assert_eq!(result(&once, "two").miss.as_deref(), Some("not recorded"));
    // Against a baseline that passed both, the level regresses only with
    // the case that missed every time.
    let baseline = corpus.score(&[recording("one", 10), recording("two", 20)].join("\n"));
    assert_eq!(baseline.passed(), 2);
    assert_eq!(score.regressions(&baseline).len(), 1);
    let flaky = corpus.score(
        &[
            recording("one", 11),
            recording("two", 21),
            recording("one", 10),
            recording("two", 20),
        ]
        .join("\n"),
    );
    assert!(flaky.regressions(&baseline).is_empty());
    assert_eq!(flaky.passed_again().count(), 2);
}

/// A composed sheet is judged on four scores apart (ADR-0041 §9, #358):
/// the example passes; each sheet that fails one score alone fails with
/// that score's name.
#[test]
fn a_sheet_is_judged_on_structure_agreement_dimensions_and_print_scale() {
    let sheet = |extra_view: &str, datum_views: &str, dim: f64, scale: u32| {
        serde_json::from_str::<serde_json::Value>(&format!(r#"[
            {{"op": "title_block", "paper": "A3", "scale": {scale}, "title": "BRACKET", "projection": "third", "at": [0, 0]}},
            {{"op": "datum", "name": "h", "axis": "height", "value": 60, "views": {datum_views}}},
            {{"op": "view", "id": "front", "placed": "principal", "operations": [
                {{"op": "rectangle", "corner": [0, 0], "opposite": [80, {{"datum": "h"}}]}},
                {{"op": "dim_chain", "points": [[0, 0], [{dim}, 0]], "side": "below"}}]}}
            {extra_view}
        ]"#)).unwrap()
    };
    let left = r#",{"op": "view", "id": "left", "placed": "projected", "of": "front", "looking": "from_left", "operations": [
                {"op": "rectangle", "corner": [-40, 0], "opposite": [0, {"datum": "h"}]}]}"#;
    let cases = format!(
        r#"{{"name": "s", "lang": "en", "prompt": "A bracket's sheet", "sheet": {{"scale": 1, "views": ["front", "left"], "datums": [{{"axis": "height", "value": 60, "views": 2}}], "dimensions": [80]}}, "example": {}}}"#,
        sheet(left, r#"["front", "left"]"#, 80.0, 1)
    );
    let corpus = Corpus {
        level: "test".to_owned(),
        cases: Corpus::parse(&cases).unwrap(),
    };
    assert!(corpus.faults().is_empty(), "{:?}", corpus.faults());
    let miss = |intent: serde_json::Value| {
        let case = &corpus.cases[0];
        let intent = serde_json::json!({"version": cad_intent::VERSION, "operations": intent});
        let content = serde_json::json!({"reply": "The sheet.", "intent": intent});
        let line = serde_json::json!({"name": "s", "request": crate::evaluation::request(case),
            "raw": [{"content": content.to_string(), "usage": {"input": 1, "cached_input": 0, "output": 1}}]})
        .to_string();
        corpus.score(&line).results[0].miss.clone()
    };
    assert_eq!(miss(sheet(left, r#"["front", "left"]"#, 80.0, 1)), None);
    // Each score failed alone.
    let no_left = miss(sheet("", r#"["front"]"#, 80.0, 1)).unwrap();
    assert!(no_left.starts_with("structure: no left view"), "{no_left}");
    // Typed instead of drawn at the datum, the height still agrees.
    let typed = left.replace(r#"{"datum": "h"}"#, "60");
    assert_eq!(miss(sheet(&typed, r#"["front"]"#, 80.0, 1)), None);
    // So with the side view's reference point elsewhere: a position is
    // measured from the object's floor.
    let lowered = r#",{"op": "view", "id": "left", "placed": "projected", "of": "front", "looking": "from_left", "operations": [
                {"op": "rectangle", "corner": [-40, -30], "opposite": [0, 30]}]}"#;
    assert_eq!(miss(sheet(lowered, r#"["front"]"#, 80.0, 1)), None);
    // A side view placed free, saying it looks from the left, is the left
    // view and agrees as one: structure and agreement read its `looking`.
    let free_left = r#",{"op": "view", "id": "left", "placed": "free", "looking": "from_left", "operations": [
                {"op": "rectangle", "corner": [-40, 0], "opposite": [0, 60]}]}"#;
    assert_eq!(miss(sheet(free_left, r#"["front"]"#, 80.0, 1)), None);
    // A circle centred at the height is at it: a hub round a shaft.
    let hub = r#",{"op": "view", "id": "left", "placed": "projected", "of": "front", "looking": "from_left", "operations": [
                {"op": "rectangle", "corner": [-40, 0], "opposite": [0, 30]},
                {"op": "circle", "center": [-20, 60], "radius": 10}]}"#;
    assert_eq!(miss(sheet(hub, r#"["front"]"#, 80.0, 1)), None);
    // The side view drawn to another height does not.
    let taller = left.replace(r#"{"datum": "h"}"#, "65");
    let one_view = miss(sheet(&taller, r#"["front"]"#, 80.0, 1)).unwrap();
    assert!(one_view.starts_with("agreement:"), "{one_view}");
    let wrong_size = miss(sheet(left, r#"["front", "left"]"#, 70.0, 1)).unwrap();
    assert!(
        wrong_size.starts_with("dimensions: 80 is not dimensioned"),
        "{wrong_size}"
    );
    let wrong_scale = miss(sheet(left, r#"["front", "left"]"#, 80.0, 2)).unwrap();
    assert!(wrong_scale.starts_with("print scale:"), "{wrong_scale}");
}

/// A request whose right answer is a question or a stated conflict
/// (#365): no document, and a reply that says what is missing — one of
/// each entry's words; a drawing that guesses is a miss, and so is a reply
/// that does not say it.
#[test]
fn a_case_that_asks_is_met_by_saying_what_is_missing_and_drawing_nothing() {
    let cases = r#"{"name": "stair", "lang": "en", "prompt": "Draw a staircase to the upper floor, 90 cm wide", "asks": ["height|floor to floor|storey"]}"#;
    let corpus = Corpus {
        level: "test".to_owned(),
        cases: Corpus::parse(cases).unwrap(),
    };
    assert!(matches!(corpus.cases[0].expected, Expected::Asks(_)));
    assert!(corpus.faults().is_empty(), "{:?}", corpus.faults());
    let recording = |reply: &str, intent: serde_json::Value| {
        let case = &corpus.cases[0];
        let content = serde_json::json!({"reply": reply, "intent": intent, "alternatives": null});
        serde_json::json!({"name": "stair", "request": crate::evaluation::request(case),
            "raw": [{"content": content.to_string(), "usage": {"input": 1, "cached_input": 0, "output": 1}}]})
        .to_string()
    };
    let asked = corpus.score(&recording(
        "What is the floor-to-floor height? A stair is sized by Blondel's rule from it.",
        serde_json::Value::Null,
    ));
    assert_eq!(asked.passed(), 1, "{:?}", asked.results);
    let guessed = corpus.score(&recording(
        "I have drawn the stair for a storey of 2.8 m, since the height was not given in the request.",
        serde_json::json!({"version": cad_intent::VERSION, "operations": [
            {"op": "stair", "height": 2800, "width": 900, "at": [0, 0]}]}),
    ));
    assert!(
        guessed.results[0]
            .miss
            .as_deref()
            .unwrap()
            .starts_with("drew a guess"),
        "{:?}",
        guessed.results
    );
    let vague = corpus.score(&recording(
        "I need more information.",
        serde_json::Value::Null,
    ));
    assert!(
        vague.results[0]
            .miss
            .as_deref()
            .unwrap()
            .starts_with("the reply does not say height|floor to floor|storey"),
        "{:?}",
        vague.results
    );
}

/// A drawing from an image is judged on four scores apart (ADR-0042 §8,
/// #530): the same drawing passes wherever it is placed and however its
/// lines are drawn, and each score fails alone, by its name.
#[test]
fn a_drawing_from_an_image_is_judged_on_sizes_structure_dimensions_and_placement() {
    use serde_json::{Value, json};
    // Two rooms, 60 × 40, with a hole in the left one.
    let case = r#"{"name": "t", "lang": "en", "prompt": "Draw this from my sketch, and dimension its width", "image": {"file": "sketch-plate.jpg"},
        "traced": {"size": [60, 40], "corners": [[0, 0], [60, 0], [60, 40], [0, 40], [30, 0]], "holes": [[10, 20, 8]], "regions": 2, "dimensions": [60], "marks": [[100, 1400, 0, 0], [1600, 400, 60, 40]]},
        "example": [
            {"op": "polyline", "points": [[0, 0], [60, 0], [60, 40], [0, 40]], "closed": true},
            {"op": "line", "points": [[30, 0], [30, 40]]},
            {"op": "circle", "center": [10, 20], "radius": 4},
            {"op": "dim_linear", "from": [0, 0], "to": [60, 0], "at": [30, -10]},
            {"op": "underlay", "marks": [{"pixel": [100, 1400], "point": [0, 0]}, {"pixel": [1600, 400], "point": [60, 40]}]}]}"#
        .replace('\n', " ");
    let corpus = Corpus {
        level: "test".to_owned(),
        cases: Corpus::parse_in(&case, &root().join("l7")).unwrap(),
    };
    assert!(corpus.faults().is_empty(), "{:?}", corpus.faults());
    let example = serde_json::from_str::<Value>(&case).unwrap()["example"].clone();
    let miss = |operations: Value| {
        let intent = json!({"version": cad_intent::VERSION, "operations": operations});
        let content = json!({"reply": "The two rooms, drawn from the sketch.", "intent": intent});
        let line = json!({"name": "t", "request": crate::evaluation::request(&corpus.cases[0]),
            "raw": [{"content": content.to_string(), "usage": {"input": 1, "cached_input": 0, "output": 1}}]})
        .to_string();
        corpus.score(&line).results[0].miss.clone()
    };
    // The example with its operation `index` another.
    let with = |index: usize, operation: Value| {
        let mut operations = example.clone();
        operations[index] = operation;
        miss(operations)
    };
    let without = |index: usize| {
        let mut operations = example.clone();
        operations.as_array_mut().unwrap().remove(index);
        miss(operations)
    };
    assert_eq!(miss(example.clone()), None);

    // The same rooms elsewhere, their walls drawn as separate lines, one
    // of them in two pieces and overlapping itself.
    assert_eq!(
        miss(json!([
            {"op": "segments", "segments": [[[100, 50], [140, 50]], [[120, 50], [160, 50]], [[160, 50], [160, 90]], [[160, 90], [100, 90]], [[100, 90], [100, 50]], [[130, 50], [130, 90]]]},
            {"op": "circle", "center": [110, 70], "radius": 4},
            {"op": "dim_linear", "from": [100, 50], "to": [160, 50], "at": [130, 40]},
            {"op": "underlay", "marks": [{"pixel": [100, 1400], "point": [100, 50]}, {"pixel": [1600, 400], "point": [160, 90]}]}
        ])),
        None
    );

    // Sizes: the outline's, a corner's, a hole's.
    let taller = with(
        0,
        json!({"op": "polyline", "points": [[0, 0], [60, 0], [60, 41], [0, 41]], "closed": true}),
    );
    assert_eq!(
        taller.unwrap(),
        "sizes: the outline is 60.00 × 41.00, not 60 × 40"
    );
    let shifted = with(1, json!({"op": "line", "points": [[31, 0], [31, 40]]}));
    assert_eq!(shifted.unwrap(), "sizes: no corner at 30, 0 of the outline");
    let wider = with(2, json!({"op": "circle", "center": [10, 20], "radius": 5}));
    assert_eq!(wider.unwrap(), "sizes: no hole of 8 at 10, 20");

    // Structure: a wall that stops short leaves one region of the two; a
    // hole more than the image shows.
    let short = with(1, json!({"op": "line", "points": [[30, 0], [30, 30]]}));
    assert_eq!(
        short.unwrap(),
        "structure: the lines close 1 regions, not 2"
    );
    let mut more = example.clone();
    more.as_array_mut()
        .unwrap()
        .insert(0, json!({"op": "circle", "center": [45, 20], "radius": 4}));
    assert_eq!(miss(more).unwrap(), "structure: 2 circles, not 1");

    // Dimensions, asked for and not given.
    assert_eq!(without(3).unwrap(), "dimensions: 60 is not dimensioned");

    // Placement: no image, and one at the pixels of a copy shrunk to 0.89,
    // as the provider's was (cadslate2d-ai-service#33).
    assert_eq!(
        without(4).unwrap(),
        "placement: 0 images lie under the drawing, not 1"
    );
    let under = |k: f64| {
        json!({"op": "underlay", "marks": [
            {"pixel": [100.0 * k, 1400.0 * k], "point": [0, 0]},
            {"pixel": [1600.0 * k, 400.0 * k], "point": [60, 40]}]})
    };
    assert_eq!(with(4, under(0.99)), None);
    let shrunk = with(4, under(0.89)).unwrap();
    assert!(shrunk.starts_with("placement: the image is"), "{shrunk}");
    // No score is of an image the request does not want.
    let mut bare = corpus.clone();
    if let Expected::Traced { wanted, .. } = &mut bare.cases[0].expected {
        wanted.marks.clear();
    }
    assert!(
        bare.faults()[0].contains("wants none"),
        "{:?}",
        bare.faults()
    );
}

/// An L is not the rectangle round it, though both have its size: where
/// the sizes do not say where every corner is, how many it turns at does.
/// A side drawn in two pieces turns nowhere.
#[test]
fn an_outline_turns_at_as_many_corners_as_the_image_shows() {
    let l7 = Corpus::read(&root().join("l7")).unwrap();
    let leopold = l7.cases.iter().find(|c| c.name == "leopold-en").unwrap();
    let Expected::Traced { wanted, .. } = &leopold.expected else {
        panic!("not a drawing from an image");
    };
    let missed = |points: serde_json::Value| {
        let mut h = crate::testing::Harness::new();
        let document = serde_json::json!({"version": cad_intent::VERSION, "operations": [
            {"op": "polyline", "points": points, "closed": true}]});
        h.session
            .run_intent(&cad_intent::parse(&document.to_string()).unwrap())
            .unwrap();
        wanted.missed(h.session.drawing()).unwrap()
    };
    let (w, h) = (6845.3, 5588.0);
    assert_eq!(
        missed(serde_json::json!([[0, 0], [w, 0], [w, h], [0, h]])),
        "structure: the outline turns at 4 corners, not 6"
    );
    // The L, its front drawn in two pieces: right but for the image.
    let l = missed(serde_json::json!([
        [0, 0],
        [3000, 0],
        [w, 0],
        [w, h],
        [3073.4, h],
        [3073.4, 3759.2],
        [0, 3759.2]
    ]));
    assert!(l.starts_with("placement:"), "{l}");
}

/// An opening is two loose ends, whichever way the wall round it is drawn;
/// a room closed where the image leaves a door has none.
#[test]
fn an_opening_the_image_leaves_is_left() {
    let l7 = Corpus::read(&root().join("l7")).unwrap();
    let studio = l7.cases.iter().find(|c| c.name == "studio-en").unwrap();
    let Expected::Traced { wanted, .. } = &studio.expected else {
        panic!("not a drawing from an image");
    };
    let missed = |operations: serde_json::Value| {
        let mut h = crate::testing::Harness::new();
        let document =
            serde_json::json!({"version": cad_intent::VERSION, "operations": operations});
        h.session
            .run_intent(&cad_intent::parse(&document.to_string()).unwrap())
            .unwrap();
        wanted.missed(h.session.drawing()).unwrap()
    };
    // Right but for the image, which this drawing has none of.
    let open = missed(serde_json::json!([
        {"op": "segments", "segments": [[[0, 0], [1200, 0]], [[2100, 0], [5000, 0]], [[5000, 0], [5000, 4000]], [[5000, 4000], [0, 4000]], [[0, 4000], [0, 0]]]}
    ]));
    assert!(open.starts_with("placement:"), "{open}");
    let closed = missed(serde_json::json!([
        {"op": "polyline", "points": [[0, 0], [1200, 0], [2100, 0], [5000, 0], [5000, 4000], [0, 4000]], "closed": true}
    ]));
    assert_eq!(closed, "structure: the lines close 1 regions, not 0");
}
