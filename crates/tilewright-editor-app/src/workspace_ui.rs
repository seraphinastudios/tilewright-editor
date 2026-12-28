// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Application-owned layout and input routing. No SDL, GPU, projection or text painter.

use tilewright_source::VariantChoice;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}
impl Rect {
    pub fn contains(self, x: u32, y: u32) -> bool {
        x.checked_sub(self.x).is_some_and(|x| x < self.width)
            && y.checked_sub(self.y).is_some_and(|y| y < self.height)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Control {
    Select,
    Move,
    Terrain,
    Place,
    /// Zone mode: the zone overlay, its legend and the zone brush.
    Zone,
    /// Show or hide the zone overlay outside Zone mode.
    ZoneOverlay,
    /// Show or hide the height tint, in every mode.
    HeightOverlay,
    /// The sidebar's Layers row: list or fold the rows of the render
    /// layers, which show or hide each.
    LayerList,
    /// A row of the sidebar's Layers group: show or hide this render layer
    /// of the World profile in the view, for this session only (ADR 0021,
    /// E3). View state: nothing is written to the World.
    LayerVisibility(String),
    /// A row of the list of everything drawn under the last click: select
    /// it (ADR 0024).
    StackEntry(tilewright_editor_preview::SelectionKey),
    /// Move the selected object within its render layer and sub-layer on its
    /// tile (ADR 0024).
    Order(tilewright_editor_ui::stack_order::StackMove),
    /// Type the selected object's sub-layer.
    SubLayer,
    /// The sidebar's View row: turn the isometric view a quarter turn
    /// clockwise (ADR 0022). View state: nothing is written to the World.
    TurnView,
    /// The sidebar's Animation row: pause or play the view's animations
    /// (ADR 0023). View state: nothing is written to the World.
    AnimationPlay,
    /// The sidebar's Step row: pause, and move the view clock to the next
    /// frame change of the animations the view draws.
    AnimationStep,
    /// The sidebar's Scrub row: a click along it pauses and sets the view
    /// clock to that fraction of the catalog's longest animation period.
    AnimationScrub,
    /// Sculpt mode: raise and lower heights with the brush; offered only
    /// when the catalog grants `editing.heights`.
    Sculpt,
    /// Sculpt mode: what a drag does, raise or lower.
    SculptTool(tilewright_editor_ui::tools::SculptTool),
    /// Sculpt mode: how far one stroke raises or lowers (1 or 8).
    SculptStep(u16),
    /// Sculpt mode and Grade road: turn Keep walkable on or off; offered
    /// only when the World profile has movement limits.
    KeepWalkable,
    /// Sculpt mode's Cliff tool: switch the side the next cliff drops on.
    CliffSide,
    /// A row of the zone palette: paint this zone, or the default zone.
    ZonePalette(tilewright_editor_ui::tools::ZoneChoice),
    /// Edit the chosen zone's display name in the text draft.
    ZoneName,
    /// List or hide the chosen zone's parent choices.
    ZoneParents,
    /// Make this zone the chosen zone's parent; `None` makes it top level.
    ZoneParent(Option<String>),
    /// Type a new zone under this parent (`None`: at the top level).
    ZoneCreate(Option<String>),
    /// Delete the chosen zone, when it is unused.
    ZoneDelete,
    /// Anchor mode: anchor and portal badges, the anchor list and anchor
    /// editing.
    Anchor,
    /// A row of the anchor list: choose this anchor.
    AnchorChoose(String),
    /// Type the id of a new anchor on the selected tile.
    AnchorCreate,
    /// Move the chosen anchor to the selected tile.
    AnchorMove,
    /// Delete the chosen anchor, when no portal names it.
    AnchorDelete,
    /// Show or hide the anchors the selected object's portal may target.
    PortalAnchors,
    /// Target this anchor with the selected object's portal.
    PortalAnchor {
        plane: String,
        anchor: String,
    },
    /// Begin or end the step where the next click on a tile of the view
    /// becomes the selected object's portal target.
    PortalPick,
    /// Type the selected object's portal target as plane, layer and tile.
    PortalLocation,
    /// Clear the selected object's portal.
    PortalClear,
    Clear,
    Delete,
    Undo,
    Redo,
    Coordinates,
    Nudge([i64; 2]),
    BrushSize(i8),
    BrushShape,
    /// Terrain mode: what a press does, the brush, fill or replace.
    TerrainRule(tilewright_editor_ui::tools::TerrainRule),
    /// Terrain mode: apply this existing height edit over the cells of
    /// the last road built.
    GradeRoad(tilewright_editor_ui::road::RoadGrade),
    Field(String),
    Palette {
        grid: String,
        prototype: String,
    },
    /// The Empty row of this grid in Terrain mode's palette ("Clear
    /// override" on a grid transitions draw into): the brush, Fill,
    /// Replace and Road erase it.
    ErasePalette(String),
    /// Terrain mode: turn Match by terrain on or off; offered only when
    /// the chosen terrain is of the profile's transitions terrain layer.
    MatchTerrain,
    /// A row of Terrain mode's scatter palettes: the brush scatters this
    /// catalog palette (`editing.palettes`) instead of one terrain.
    ScatterPalette(String),
    /// A row of Terrain mode's road styles, listed with the Road rule:
    /// the Road rule draws this catalog road style (`editing.road_styles`)
    /// as one `draw_road` instead of painting one terrain.
    RoadStyle(String),
    /// A row of the Place palette: choose this prototype.
    PlacePalette(String),
    /// Place mode's Erase objects row: a press-drag then erases the
    /// granted objects under the brush, one `remove_objects` per stroke.
    EraseObjects,
    /// A row that makes Place mode's brush scatter objects, one
    /// `scatter_objects` per stroke (ADR 0026): the catalog scatter of this
    /// name (`editing.scatters`), or `None` for the chosen prototype.
    ScatterObjects(Option<String>),
    /// Scatter denser (`true`) or thinner.
    ScatterDensity(bool),
    /// Scatter further apart (`true`) or closer together.
    ScatterDistance(bool),
    /// Star or unstar the mode's chosen value in the person's favourites.
    FavouriteStar,
    /// Move the mode's chosen value one place up its favourites.
    FavouriteRaise,
    /// Remove this favourite, which the catalog does not grant.
    FavouriteRemove(tilewright_editor_ui::favourites::Favourite),
    /// The Place palette filter field, unfocused: focus it.
    PaletteFilter,
    /// A row of Place mode's stamps: put this catalog stamp
    /// (`editing.stamps`) down instead of one prototype.
    StampPalette(String),
    /// Turn the chosen stamp a quarter turn clockwise (R).
    StampTurn,
    /// Flip the chosen stamp left to right on screen (M).
    StampMirror,
    /// Turn the next placement's facing one step clockwise (R), while a
    /// prototype with a catalog `facing` is chosen (ADR 0022).
    FacingTurn,
    /// The next look of the chosen prototype (V), while it has variants
    /// (ADR 0025).
    LookNext,
    /// A row under the chosen prototype in the Place palette: give the next
    /// placements this look, `None` for its mix `default`.
    Look {
        proto: String,
        look: Option<VariantChoice>,
    },
    /// Show or hide the selected object's list of looks.
    ObjectLooks,
    /// A row of that list: give the selected object this look.
    ObjectLook {
        proto: String,
        look: Option<VariantChoice>,
    },
    /// Copy area (C): arm it, so a drag over the map copies the objects in
    /// a rectangle, or disarm it.
    CopyArea,
    /// Drop the copy captured from the map (Esc).
    DropCopy,
    EditDraft,
    ApplyDraft,
    CancelDraft,
}

#[derive(Clone, Debug)]
pub struct Widget {
    pub bounds: Rect,
    /// Logical layout rectangle consumed by the shared UI compiler.
    pub layout: Rect,
    pub text: String,
    pub control: Option<Control>,
    pub enabled: bool,
    pub active: bool,
    /// A preview image drawn at the start of the row, for Place palette rows.
    /// Its texture is the prototype's ready preview resource.
    pub thumbnail: Option<tilewright_render_world::TextureRef>,
    /// A solid colour square drawn where a thumbnail would be, for zone
    /// legend rows: the zone's overlay tint, opaque.
    pub swatch: Option<[f32; 4]>,
    /// A 1 px frame of this colour around the swatch, for the badge legend
    /// rows, whose badges carry the same outline.
    pub swatch_outline: Option<[f32; 4]>,
    /// The row the shared text field draws itself; the editor draws
    /// nothing there.
    pub shared: bool,
}

/// Hit rectangles use physical pixels; display rectangles retain logical units
/// for the shared UI compiler. The World scene retains the full target;
/// `viewport` is its uncovered region between opaque panels. Hits preserve absolute
/// mask coordinates. Each layout/input path scales once at its own boundary.
pub struct WorkspaceUi {
    pub size: (u32, u32),
    pub viewport: Rect,
    pub sidebar: Rect,
    pub details: Rect,
    pub logical_viewport: Rect,
    pub logical_sidebar: Rect,
    pub logical_details: Rect,
    pub widgets: Vec<Widget>,
    /// The logical row reserved for the shared text field, when laid out.
    pub shared_field: Option<Rect>,
    logical: (u32, u32),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Hit {
    Control(Control),
    /// Every panel pixel consumes input, including blank and disabled rows.
    Panel,
    World(u32, u32),
    Outside,
}

impl WorkspaceUi {
    pub fn new(logical: (u32, u32), physical_size: (u32, u32)) -> Self {
        let top = 48.min(logical.1);
        let sidebar_width = 320.min(logical.0 / 2);
        let details = 180.min(logical.1.saturating_sub(top) / 2);
        let mut ui = Self {
            size: physical_size,
            viewport: Rect {
                x: 0,
                y: 0,
                width: 0,
                height: 0,
            },
            sidebar: Rect {
                x: 0,
                y: 0,
                width: 0,
                height: 0,
            },
            details: Rect {
                x: 0,
                y: 0,
                width: 0,
                height: 0,
            },
            logical_viewport: Rect {
                x: 0,
                y: 0,
                width: 0,
                height: 0,
            },
            logical_sidebar: Rect {
                x: 0,
                y: 0,
                width: 0,
                height: 0,
            },
            logical_details: Rect {
                x: 0,
                y: 0,
                width: 0,
                height: 0,
            },
            widgets: Vec::new(),
            shared_field: None,
            logical,
        };
        ui.logical_viewport = Rect {
            x: 0,
            y: top,
            width: logical.0 - sidebar_width,
            height: logical.1 - top - details,
        };
        ui.logical_sidebar = Rect {
            x: logical.0 - sidebar_width,
            y: top,
            width: sidebar_width,
            height: logical.1 - top,
        };
        ui.logical_details = Rect {
            x: 0,
            y: logical.1 - details,
            width: logical.0 - sidebar_width,
            height: details,
        };
        ui.viewport = ui.scale(ui.logical_viewport);
        ui.sidebar = ui.scale(ui.logical_sidebar);
        ui.details = ui.scale(ui.logical_details);
        ui
    }

    /// Logical layout rectangle to physical pixels, as hit bounds use.
    pub fn scale(&self, rect: Rect) -> Rect {
        let scale = |value: u32, axis: usize| -> u32 {
            let (from, to) = if axis == 0 {
                (self.logical.0, self.size.0)
            } else {
                (self.logical.1, self.size.1)
            };
            if from == 0 {
                return 0;
            }
            u32::try_from(u64::from(value) * u64::from(to) / u64::from(from)).unwrap_or(to)
        };
        let x = scale(rect.x, 0);
        let y = scale(rect.y, 1);
        Rect {
            x,
            y,
            width: scale(rect.x.saturating_add(rect.width), 0).saturating_sub(x),
            height: scale(rect.y.saturating_add(rect.height), 1).saturating_sub(y),
        }
    }

    pub fn widget(
        &mut self,
        bounds: Rect,
        text: impl Into<String>,
        control: Option<Control>,
        enabled: bool,
        active: bool,
    ) {
        let layout = bounds;
        let bounds = self.scale(bounds);
        if bounds.width > 0
            && bounds.height > 0
            && bounds.x.saturating_add(bounds.width) <= self.size.0
            && bounds.y.saturating_add(bounds.height) <= self.size.1
        {
            self.widgets.push(Widget {
                bounds,
                layout,
                text: text.into(),
                control,
                enabled,
                active,
                thumbnail: None,
                swatch: None,
                swatch_outline: None,
                shared: false,
            });
        }
    }

    /// Reserve `bounds` for the shared text field: a click there edits
    /// the draft; the shared field draws it.
    pub fn shared_editable(&mut self, bounds: Rect) {
        let before = self.widgets.len();
        self.widget(bounds, String::new(), Some(Control::EditDraft), true, false);
        // A field outside the window is not laid out: its row (caret,
        // input-method geometry) must never land on another widget.
        if self.widgets.len() > before
            && let Some(widget) = self.widgets.last_mut()
        {
            widget.shared = true;
            self.shared_field = Some(bounds);
        }
    }

    pub fn sidebar_x(&self) -> u32 {
        self.logical.0 - 320.min(self.logical.0 / 2) + 10
    }
    pub fn sidebar_width(&self) -> u32 {
        320.min(self.logical.0 / 2).saturating_sub(20)
    }
    pub fn details_y(&self) -> u32 {
        self.logical.1 - 180.min(self.logical.1.saturating_sub(48) / 2)
    }
    pub fn logical_size(&self) -> (u32, u32) {
        self.logical
    }
    pub fn logical_height(&self) -> u32 {
        self.logical.1
    }

    pub fn hit(&self, x: u32, y: u32) -> Hit {
        if x >= self.size.0 || y >= self.size.1 {
            return Hit::Outside;
        }
        for widget in self.widgets.iter().rev() {
            if widget.bounds.contains(x, y) {
                return match &widget.control {
                    Some(control) if widget.enabled => Hit::Control(control.clone()),
                    _ => Hit::Panel,
                };
            }
        }
        if self.viewport.contains(x, y) {
            Hit::World(x, y)
        } else {
            Hit::Panel
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_outside_the_window_reserves_no_row() {
        let mut ui = WorkspaceUi::new((720, 480), (720, 480));
        let button = Rect {
            x: 410,
            y: 452,
            width: 300,
            height: 26,
        };
        ui.widget(button, "Apply", Some(Control::ApplyDraft), true, false);
        ui.shared_editable(Rect {
            x: 410,
            y: 490,
            width: 300,
            height: 30,
        });
        assert_eq!(ui.widgets.len(), 1);
        assert!(!ui.widgets[0].shared);
        assert_eq!(ui.shared_field, None);
        assert_eq!(ui.hit(500, 460), Hit::Control(Control::ApplyDraft));
        // A field inside the window reserves its row.
        let inside = Rect {
            x: 410,
            y: 400,
            width: 300,
            height: 30,
        };
        ui.shared_editable(inside);
        assert_eq!(ui.widgets.len(), 2);
        assert!(ui.widgets[1].shared);
        assert_eq!(ui.shared_field, Some(inside));
        assert_eq!(ui.widgets[1].control, Some(Control::EditDraft));
    }

    #[test]
    fn dpi_and_panel_offset_preserve_absolute_mask_pixels() {
        let ui = WorkspaceUi::new((960, 640), (1920, 1280));
        assert_eq!(
            ui.viewport,
            Rect {
                x: 0,
                y: 96,
                width: 1280,
                height: 824
            }
        );
        assert_eq!(ui.hit(18, 110), Hit::World(18, 110));
        assert_eq!(ui.hit(1280, 110), Hit::Panel);
        assert_eq!(ui.hit(18, 920), Hit::Panel);
        assert_eq!(ui.hit(1920, 110), Hit::Outside);
    }

    #[test]
    fn blank_and_disabled_panel_pixels_never_reach_world() {
        let mut ui = WorkspaceUi::new((960, 640), (960, 640));
        ui.widget(
            Rect {
                x: 650,
                y: 90,
                width: 100,
                height: 30,
            },
            "disabled",
            Some(Control::Undo),
            false,
            false,
        );
        assert_eq!(ui.hit(660, 100), Hit::Panel);
        assert_eq!(ui.hit(800, 500), Hit::Panel);
        ui.widget(
            Rect {
                x: 10,
                y: 8,
                width: 80,
                height: 30,
            },
            "Select",
            Some(Control::Select),
            true,
            true,
        );
        assert_eq!(ui.hit(20, 20), Hit::Control(Control::Select));
    }

    #[test]
    fn resized_nonuniform_dpi_keeps_absolute_mask_pixels() {
        let ui = WorkspaceUi::new((800, 600), (1200, 1200));
        assert_eq!(
            ui.hit(ui.viewport.x + 5, ui.viewport.y + 9),
            Hit::World(ui.viewport.x + 5, ui.viewport.y + 9)
        );
        assert_eq!(ui.hit(ui.viewport.width, ui.viewport.y), Hit::Panel);
        let empty = WorkspaceUi::new((0, 0), (0, 0));
        assert_eq!(empty.hit(0, 0), Hit::Outside);
    }
}

#[cfg(test)]
mod dpi_tests {
    use super::*;
    #[test]
    fn shared_logical_layout_and_physical_hit_bounds_agree_at_supported_dpi() {
        for (width, height, x, y) in [
            (960, 640, 10, 60),
            (1200, 800, 12, 75),
            (1440, 960, 15, 90),
            (1920, 1280, 20, 120),
        ] {
            let mut ui = WorkspaceUi::new((960, 640), (width, height));
            let layout = Rect {
                x: 10,
                y: 60,
                width: 80,
                height: 26,
            };
            ui.widget(layout, "Test", Some(Control::Select), true, false);
            assert_eq!(ui.widgets[0].layout, layout);
            assert_eq!((ui.widgets[0].bounds.x, ui.widgets[0].bounds.y), (x, y));
            assert_eq!(ui.hit(x, y), Hit::Control(Control::Select));
            assert_eq!(
                ui.hit(ui.widgets[0].bounds.x + ui.widgets[0].bounds.width, y),
                Hit::World(ui.widgets[0].bounds.x + ui.widgets[0].bounds.width, y)
            );
        }
    }
}
