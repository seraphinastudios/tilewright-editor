// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The editor's slope and fall marks equal World's reference rule: every
//! plane vector of World's `fixtures/movement/vectors.json` (copied into
//! `tests/fixtures/movement/`, see PROVENANCE.md) run through
//! [`movement::judged_sides`], the builder the height tint's marks, legend
//! and inspector use, gives exactly the vector's judged edges.
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use tilewright_editor_ui::heights::cell_height;
use tilewright_editor_ui::movement::{self, Side, Sides};
use tilewright_source::{Chunk, Grid, Move, Movement, Object, Plane, PlaneKind};

const SIZE: usize = 32;

fn vectors() -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/movement/vectors.json");
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn integer(value: &Value) -> i64 {
    value.as_i64().expect("an integer")
}

/// The tiles a vector chunk lists under `key`: cell index and height.
fn listed(chunk: &Value, key: &str) -> Vec<(usize, Option<i32>)> {
    chunk
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .map(|tile| {
            let tile = tile.as_array().unwrap();
            let x = usize::try_from(integer(&tile[0])).unwrap();
            let y = usize::try_from(integer(&tile[1])).unwrap();
            let height = tile.get(2).map(|h| i32::try_from(integer(h)).unwrap());
            (y * SIZE + x, height)
        })
        .collect()
}

/// A grid with a cell set at each listed tile.
fn grid(tiles: &[(usize, Option<i32>)]) -> Grid {
    let mut grid = Grid {
        palette: Vec::new(),
        cells: vec![0; SIZE * SIZE],
    };
    if !tiles.is_empty() {
        grid.palette.push("value".into());
        for (index, _) in tiles {
            grid.cells[*index] = 1;
        }
    }
    grid
}

fn object(index: usize) -> Object {
    Object {
        uid: None,
        at: Some([
            u16::try_from(index % SIZE).unwrap(),
            u16::try_from(index / SIZE).unwrap(),
        ]),
        proto: "thing".into(),
        variant: None,
        layer: None,
        sub_layer: 0,
        z: 0,
        fields: Vec::new(),
        portal: None,
        inventory: Vec::new(),
        custom: None,
    }
}

/// The vector's plane, and the bounds of all its chunks in tiles.
fn plane(chunks: &Value) -> (Plane, [i64; 4]) {
    let mut plane = Plane {
        id: "vectors".into(),
        title: None,
        kind: PlaneKind::Shared,
        chunk_size: 32,
        default_zone: None,
        canonical: String::new(),
        zones: BTreeMap::new(),
        anchors: BTreeMap::new(),
        stairwells: BTreeMap::new(),
        chunks: BTreeMap::new(),
    };
    let (mut low, mut high) = ([i64::MAX; 2], [i64::MIN; 2]);
    for chunk in chunks.as_array().unwrap() {
        let layer = i32::try_from(integer(&chunk["layer"])).unwrap();
        let at = [integer(&chunk["chunk"][0]), integer(&chunk["chunk"][1])];
        for axis in 0..2 {
            low[axis] = low[axis].min(at[axis]);
            high[axis] = high[axis].max(at[axis]);
        }
        let mut heights = vec![0; SIZE * SIZE];
        for (index, height) in listed(chunk, "heights") {
            heights[index] = height.unwrap();
        }
        let built = Chunk {
            path: String::new(),
            ground: vec![grid(&listed(chunk, "ground"))],
            heights,
            zones: grid(&listed(chunk, "zone")),
            objects: listed(chunk, "objects")
                .into_iter()
                .map(|(index, _)| object(index))
                .collect(),
        };
        assert!(plane.chunks.insert((layer, at[0], at[1]), built).is_none());
    }
    let size = i64::try_from(SIZE).unwrap();
    let bounds = [
        low[0] * size,
        low[1] * size,
        (high[0] - low[0] + 1) * size,
        (high[1] - low[1] + 1) * size,
    ];
    (plane, bounds)
}

fn read_movement(value: &Value) -> Option<Movement> {
    (!value.is_null()).then(|| Movement {
        max_step: u32::try_from(integer(&value["max_step"])).unwrap(),
        fall_unit: u32::try_from(integer(&value["fall_unit"])).unwrap(),
    })
}

fn read_move(value: &Value) -> Move {
    match value.as_str() {
        Some("step") => Move::Step,
        Some("blocked") => Move::Blocked,
        Some(other) => panic!("unknown move {other}"),
        None => Move::Fall(u32::try_from(integer(&value["fall"])).unwrap()),
    }
}

type Edge = ([i64; 2], [i64; 2], [i32; 2], Move, Move);

/// Every judged edge the sides describe, each once, from its `a` tile; the
/// `b` tile's side must agree.
fn edges(plane: &Plane, layer: i32, sides: &BTreeMap<[i64; 2], Sides>) -> Vec<Edge> {
    let mut found = Vec::new();
    for (a, judged) in sides {
        for (side, back) in [(Side::PlusX, Side::MinusX), (Side::PlusY, Side::MinusY)] {
            let Some(a_to_b) = judged[side.index()] else {
                continue;
            };
            let b = side.neighbour(*a).unwrap();
            let b_to_a = sides[&b][back.index()].expect("judged from both tiles");
            let height = |[x, y]: [i64; 2]| cell_height(plane, layer, x, y).unwrap();
            found.push((*a, b, [height(*a), height(b)], a_to_b, b_to_a));
        }
    }
    // A side is judged only with its edge: nothing judged from one tile only.
    let judged_sides: usize = sides
        .values()
        .map(|judged| judged.iter().flatten().count())
        .sum();
    assert_eq!(judged_sides, 2 * found.len());
    found
}

#[test]
fn the_marks_equal_worlds_plane_vectors() {
    let vectors = vectors();
    assert_eq!(vectors["format"], "tilewright.movement-vectors/1");
    assert_eq!(integer(&vectors["chunk_size"]), 32);
    let planes = vectors["planes"].as_array().unwrap();
    assert!(planes.len() >= 10, "{}", planes.len());
    for vector in planes {
        let name = vector["name"].as_str().unwrap();
        let movement = read_movement(&vector["movement"]);
        let layer = i32::try_from(integer(&vector["layer"])).unwrap();
        let (plane, bounds) = plane(&vector["chunks"]);
        let sides = movement::judged_sides(movement, &plane, layer, bounds);
        let found = edges(&plane, layer, &sides);
        let expect = &vector["expect"];
        assert_eq!(
            found.len(),
            usize::try_from(integer(&expect["judged"])).unwrap(),
            "{name}: judged edges"
        );
        let uneven: BTreeSet<String> = found
            .iter()
            .filter(|(_, _, heights, _, _)| heights[0] != heights[1])
            .map(|edge| format!("{edge:?}"))
            .collect();
        let expected: BTreeSet<String> = expect["edges"]
            .as_array()
            .unwrap()
            .iter()
            .map(|edge| {
                let tile = |value: &Value| [integer(&value[0]), integer(&value[1])];
                let heights = [
                    i32::try_from(integer(&edge["heights"][0])).unwrap(),
                    i32::try_from(integer(&edge["heights"][1])).unwrap(),
                ];
                let edge: Edge = (
                    tile(&edge["a"]),
                    tile(&edge["b"]),
                    heights,
                    read_move(&edge["a_to_b"]),
                    read_move(&edge["b_to_a"]),
                );
                format!("{edge:?}")
            })
            .collect();
        assert_eq!(uneven, expected, "{name}: edges whose heights differ");
        // The marks are exactly the tiles with a blocked or fall side.
        let marked: BTreeSet<[i64; 2]> = found
            .iter()
            .filter(|(.., a_to_b, b_to_a)| *a_to_b != Move::Step || *b_to_a != Move::Step)
            .flat_map(|(a, b, ..)| [*a, *b])
            .collect();
        assert_eq!(
            movement::marks(&sides)
                .keys()
                .copied()
                .collect::<BTreeSet<_>>(),
            marked,
            "{name}: marked tiles"
        );
    }
}

#[test]
fn a_view_inside_a_vector_keeps_its_edges_to_tiles_beyond_it() {
    // The marks of a view are the whole plane's, cut to the view's tiles:
    // the edges to tiles just outside it included.
    let vectors = vectors();
    for vector in vectors["planes"].as_array().unwrap() {
        let movement = read_movement(&vector["movement"]);
        let layer = i32::try_from(integer(&vector["layer"])).unwrap();
        let (plane, bounds) = plane(&vector["chunks"]);
        let whole = movement::judged_sides(movement, &plane, layer, bounds);
        for view in [
            [-3, -2, 8, 6],
            [28, 0, 8, 6],
            [0, 29, 5, 5],
            [30, 30, 4, 4],
            [24, 24, 8, 8],
            [-8, -8, 8, 8],
        ] {
            let cut = movement::judged_sides(movement, &plane, layer, view);
            let expected: BTreeMap<[i64; 2], Sides> = whole
                .iter()
                .filter(|([x, y], _)| {
                    (view[0]..view[0] + view[2]).contains(x)
                        && (view[1]..view[1] + view[3]).contains(y)
                })
                .map(|(at, judged)| (*at, *judged))
                .collect();
            assert_eq!(cut, expected, "{} in {view:?}", vector["name"]);
        }
    }
}
