//! Resolved `cds` descriptions (`brand`, `look`, `graphic`, `tone`) backed by `cgs-design`.
//! Person's verbatim words win over derived fields.

use std::collections::BTreeMap;

use cgs::descriptions::{EntryView, FieldAdjustment, MadeNotFollowed, Uses};
use cgs::door::{Bundle, Usual};
use cgs::faces;
use cgs::noun::PersonNote;
use cgs_design::number::{Compact, Form, Habit, Numbers};
use cgs_design::words::has_affirmative_phrase;
use cgs_design::{
    BrandTokens, DesignReader, Palette, PaletteOptions, PaletteRole, Shown, Spacing, SurfaceStyle,
    Typography,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::tone::{self, ToneGuidance};
use crate::usual;

/// The first name of a font stack that is a family: what a workbook can name, where `sans-serif`
/// asks for none.
pub fn named_family(stack: &[String]) -> Option<&str> {
    stack
        .iter()
        .map(|name| name.trim())
        .find(|name| !name.is_empty() && !faces::is_generic(name))
}

pub const NEUTRAL_DESCRIPTION: &str = "cgs-neutral-light";

pub type BrandParams = BrandTokens;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LookParams {
    pub brand: Option<String>,
    pub character: Vec<String>,
    pub signature: Option<String>,
    pub never: Vec<String>,
    pub polarity: String,
    pub ground: String,
    pub surface: String,
    pub surface_alt: String,
    pub ink: String,
    pub ink_muted: String,
    pub accent: String,
    pub accent_ink: String,
    pub border: String,
    pub palette: Vec<String>,
    pub info: String,
    pub success: String,
    pub warning: String,
    pub danger: String,
    pub contrast_min: f64,
    pub display_face: Vec<String>,
    pub body_face: Vec<String>,
    pub mono_face: Vec<String>,
    pub type_base_px: f64,
    pub type_ratio: f64,
    pub type_steps_px: Option<Vec<f64>>,
    pub weight_display: f64,
    pub weight_body: f64,
    pub line_height: f64,
    pub line_height_display: f64,
    pub border_width_px: f64,
    pub border_style: String,
    pub space_base_px: f64,
}

impl Default for LookParams {
    fn default() -> Self {
        let pal = Palette::neutral(cgs_design::Polarity::Light);
        let typo = Typography::neutral();
        let surf = SurfaceStyle::neutral();
        let space = Spacing::neutral();
        Self::from_blocks(
            None,
            Vec::new(),
            None,
            Vec::new(),
            &pal,
            &typo,
            &surf,
            &space,
        )
    }
}

impl LookParams {
    #[allow(clippy::too_many_arguments)]
    fn from_blocks(
        brand: Option<String>,
        character: Vec<String>,
        signature: Option<String>,
        never: Vec<String>,
        pal: &Palette,
        typo: &Typography,
        surf: &SurfaceStyle,
        space: &Spacing,
    ) -> Self {
        Self {
            brand,
            character,
            signature,
            never,
            polarity: pal.polarity.as_str().to_owned(),
            ground: pal.ground.hex(),
            surface: pal.surface.hex(),
            surface_alt: pal.surface_alt.hex(),
            ink: pal.ink.hex(),
            ink_muted: pal.ink_muted.hex(),
            accent: pal.accent.hex(),
            accent_ink: pal.accent_ink.hex(),
            border: pal.border.hex(),
            palette: pal.series.iter().map(|c| c.hex()).collect(),
            info: pal.info.hex(),
            // PASS and FAIL are words in the cells, so these two are letters. Accent, info and the
            // series are areas here (header rows, sheet tabs) and stay as they were said.
            success: pal.text.success.hex(),
            warning: pal.warning.hex(),
            danger: pal.text.danger.hex(),
            contrast_min: pal.contrast_min,
            display_face: typo.display_face.clone(),
            body_face: typo.body_face.clone(),
            mono_face: typo.mono_face.clone(),
            type_base_px: typo.type_base_px,
            type_ratio: typo.type_ratio,
            type_steps_px: typo.type_steps_px.clone(),
            weight_display: typo.weight_display,
            weight_body: typo.weight_body,
            line_height: typo.line_height,
            line_height_display: typo.line_height_display,
            border_width_px: surf.border_width_px,
            border_style: surf.border_style.clone(),
            space_base_px: space.base_px,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphicParams {
    pub look_ref: Option<String>,
    pub character: Vec<String>,
    pub signature: Option<String>,
    pub never: Vec<String>,
    pub colour_strategy: String,
    pub polarity: Option<String>,
    pub canvas_ground: String,
    pub mark_contrast_min: f64,
    pub title_align: String,
    pub source_line: String,
    pub number_format: String,
    pub gridlines: String,
    pub stroke_width_px: f64,
    pub dash_style: String,
    pub fill_opacity: f64,
    pub canvas_width_px: u32,
    pub aspect: String,
    pub padding_px: f64,
    pub element_gap_px: f64,
}

impl Default for GraphicParams {
    fn default() -> Self {
        let usual = usual::copy();
        Self {
            look_ref: None,
            character: Vec::new(),
            signature: None,
            never: Vec::new(),
            colour_strategy: usual.copied("graphic.colour-strategy"),
            polarity: None,
            canvas_ground: usual.copied("graphic.canvas-ground"),
            mark_contrast_min: usual.copied("graphic.mark-contrast-min"),
            title_align: usual.copied("graphic.title-align"),
            source_line: usual.copied("graphic.source-line"),
            number_format: usual.copied("graphic.number-format"),
            gridlines: usual.copied("graphic.gridlines"),
            // The lines of a sheet are borders. A graphic that asks for a stroke changes them.
            stroke_width_px: usual.copied("look.border-width"),
            dash_style: usual.copied("graphic.dash-style"),
            fill_opacity: usual.copied("graphic.fill-opacity"),
            canvas_width_px: usual.copied("graphic.canvas-width"),
            aspect: usual.copied("graphic.aspect"),
            padding_px: usual.copied("graphic.padding"),
            element_gap_px: usual.copied("graphic.element-gap"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ResolvedTableStyle {
    pub description_name: String,
    /// All colours with their forms; `look` holds those the workbook draws.
    pub colours: Palette,
    pub brand: BrandParams,
    pub look: LookParams,
    pub graphic: GraphicParams,
    pub tone: ToneGuidance,
    /// The language computed text is written in: the order's, else the tone's. A workbook's own
    /// number formats are the spreadsheet program's and follow its reader.
    pub language: Option<String>,
    pub entry_words: Vec<String>,
    pub used_fields: BTreeMap<String, Vec<String>>,
    pub not_followed: Vec<MadeNotFollowed>,
}

pub fn resolved_entries(
    entries: &BTreeMap<String, EntryView>,
) -> BTreeMap<&'static str, &EntryView> {
    let reader = DesignReader::new(entries, &[], None);
    let mut map = BTreeMap::new();
    for cat in ["brand", "look", "graphic", "tone"] {
        if let Some(ev) = reader.entry(cat) {
            map.insert(cat, ev);
        }
    }
    map
}

impl ResolvedTableStyle {
    /// Without an order: its language and the door's usual values are missing.
    pub fn resolve(entries: &BTreeMap<String, EntryView>, person_words: &[PersonNote]) -> Self {
        Self::resolve_for_order(entries, person_words, None, usual::copy())
    }

    pub fn resolve_for_order(
        entries: &BTreeMap<String, EntryView>,
        person_words: &[PersonNote],
        order_language: Option<&str>,
        usual: &Usual,
    ) -> Self {
        let uses = Uses::from_toml(crate::generator::USES_TOML).ok();
        let mut reader = DesignReader::new(entries, person_words, uses.as_ref())
            .with_usual(usual.or(usual::copy()));
        reader.delegate_category("tone");

        let brand = BrandTokens::read(&mut reader);
        let look_brand_ref = reader
            .reference(&["look.brand"], "brand", true)
            .map(|r| r.expr);
        let look_char = reader.opt_list(&["look.character"]).unwrap_or_default();
        let look_sig = reader.text(&["look.signature"]);
        let look_never = reader.opt_list(&["look.never"]).unwrap_or_default();

        let pal = Palette::read(
            &mut reader,
            PaletteOptions {
                allow_substrate: true,
                graphic_polarity_fallback: true,
                graphic_overrides_look_polarity: false,
            },
        );
        let typo = Typography::read(&mut reader, None);
        let surf = SurfaceStyle::read(&mut reader);
        let space = Spacing::read(&mut reader);

        let mut look = LookParams::from_blocks(
            look_brand_ref,
            look_char,
            look_sig,
            look_never,
            &pal,
            &typo,
            &surf,
            &space,
        );

        let mut graphic = resolve_graphic(&mut reader, surf.border_width_px);
        // Whoever asks for a contrast of lines wants to see them; otherwise a rule is a hairline.
        if reader.has_field("graphic.mark-contrast-min") {
            look.border = pal.marks.border.hex();
        }
        if pal.polarity == cgs_design::Polarity::Substrate
            && !reader.has_field("graphic.canvas-ground")
        {
            graphic.canvas_ground = "transparent".to_owned();
        }

        // Apply person's verbatim number-format directives; polarity is already applied in Palette::read.
        for note in person_words {
            let lower = note.text.to_ascii_lowercase();
            let prev_fmt = graphic.number_format.clone();
            if has_affirmative_phrase(&lower, "compact-si") {
                graphic.number_format = "compact-si".to_owned();
            } else if has_affirmative_phrase(&lower, "scientific") {
                graphic.number_format = "scientific".to_owned();
            } else if has_affirmative_phrase(&lower, "plain numbers") {
                graphic.number_format = "plain".to_owned();
            } else if has_affirmative_phrase(&lower, "grouped numbers") {
                graphic.number_format = "grouped".to_owned();
            }
            if graphic.number_format != prev_fmt {
                reader.override_by_person("graphic", "number-format");
            }
            if ["dark mode", "dark polarity", "dark theme"]
                .iter()
                .any(|p| has_affirmative_phrase(&lower, p))
            {
                graphic.polarity = Some("dark".to_owned());
            } else if ["light mode", "light polarity", "light theme"]
                .iter()
                .any(|p| has_affirmative_phrase(&lower, p))
            {
                graphic.polarity = Some("light".to_owned());
            }
        }

        let entry_words = reader.collect_entry_words(&["brand", "look", "graphic"]);
        let description_name = reader.joined_description_name(
            &["brand", "look", "graphic", "tone"],
            "+",
            NEUTRAL_DESCRIPTION,
        );

        let mut record = reader.finish();

        let tone = tone::resolve_tone(
            entries,
            uses.as_ref(),
            order_language,
            &mut record.used_fields,
            &mut record.not_followed,
        );

        let language = order_language
            .map(str::to_owned)
            .or_else(|| tone.language_tag.clone());

        Self {
            language,
            description_name,
            colours: pal,
            brand,
            look,
            graphic,
            tone,
            entry_words,
            used_fields: record.used_fields,
            not_followed: record.not_followed,
        }
    }

    /// The writer of computed numbers, and what to tell where their language cannot be written
    /// as the design asks.
    pub fn numbers(&self) -> (Numbers, Option<FieldAdjustment>) {
        let form = Form::named(&self.graphic.number_format).unwrap_or(Form::Plain);
        // A sheet keeps its decimals (`1.50M`) and names the billion `G`.
        let habit = Habit {
            compact: Compact {
                large_places: 2,
                keep_zeros: true,
                billion: 'G',
                ..Habit::USUAL.compact
            },
            places: 3,
            ..Habit::USUAL
        };
        Numbers::new(form, habit, self.language.as_deref())
    }

    /// Which said colours the workbook shows in another form. Only a model with checks says PASS
    /// and FAIL.
    pub fn adjustments(&self, has_checks: bool) -> Vec<FieldAdjustment> {
        let mut shown = Vec::new();
        if has_checks {
            shown.push(Shown::Text(PaletteRole::Success));
            shown.push(Shown::Text(PaletteRole::Danger));
        }
        if self.look.border != self.colours.border.hex() {
            shown.push(Shown::Mark(PaletteRole::Border));
        }
        self.colours.adjustments(&shown)
    }

    /// The faces the workbook names that nobody has: no shelf holds or stands for the family. A
    /// workbook carries no font, so the name stays and is told. The monospace face is written
    /// only into a model's sheets.
    pub fn faces_nobody_has(&self, design: &Bundle, model: bool) -> Vec<FieldAdjustment> {
        let without: Vec<&str> = design.families_without_file().collect();
        [
            ("display-face", &self.look.display_face, true),
            ("body-face", &self.look.body_face, true),
            ("mono-face", &self.look.mono_face, model),
        ]
        .into_iter()
        .filter(|(_, _, written)| *written)
        .filter_map(|(field, stack, _)| {
            let name = named_family(stack)?;
            without
                .iter()
                .any(|family| family.eq_ignore_ascii_case(name))
                .then(|| FieldAdjustment {
                    category: "look".to_owned(),
                    field: field.to_owned(),
                    requested: name.to_owned(),
                    rendered: name.to_owned(),
                    reason: format!(
                        "no shelf has a file of {name}; the workbook names it, and a reader \
                         without it shows another font"
                    ),
                })
        })
        .collect()
    }

    pub fn sheet_ground(&self) -> Option<&str> {
        match self.graphic.canvas_ground.as_str() {
            "transparent" => None,
            "look-surface" => Some(&self.look.surface),
            _ => Some(&self.look.ground),
        }
    }

    pub fn title_pt(&self) -> f64 {
        let px = match &self.look.type_steps_px {
            Some(steps) if !steps.is_empty() => *steps.last().unwrap_or(&20.0),
            _ => self.look.type_base_px * self.look.type_ratio.powi(2),
        };
        (px * 0.75 * 10.0).round() / 10.0
    }

    pub fn header_pt(&self) -> f64 {
        let px = match &self.look.type_steps_px {
            Some(steps) if steps.len() >= 2 => steps[steps.len() / 2],
            _ => self.look.type_base_px * self.look.type_ratio,
        };
        (px * 0.75 * 10.0).round() / 10.0
    }

    pub fn body_pt(&self) -> f64 {
        let px = match &self.look.type_steps_px {
            Some(steps) if !steps.is_empty() => steps[0],
            _ => self.look.type_base_px,
        };
        (px * 0.75 * 10.0).round() / 10.0
    }

    pub fn display_bold(&self) -> bool {
        self.look.weight_display >= 600.0
    }

    pub fn body_bold(&self) -> bool {
        self.look.weight_body >= 600.0
    }

    pub fn page_orientation(&self) -> &'static str {
        match self.graphic.aspect.as_str() {
            "4:5" | "9:16" => "portrait",
            _ => "landscape",
        }
    }

    pub fn design_json(&self) -> Value {
        json!({
            "description": self.description_name,
            "brand": self.brand,
            "look": self.look,
            "graphic": self.graphic,
            "tone": self.tone,
            "entryWords": self.entry_words,
            "layout": {
                "ground": self.sheet_ground(),
                "titlePt": self.title_pt(),
                "headerPt": self.header_pt(),
                "bodyPt": self.body_pt(),
                "orientation": self.page_orientation(),
            },
        })
    }
}

fn resolve_graphic(reader: &mut DesignReader<'_>, border_width_px: f64) -> GraphicParams {
    let mut out = GraphicParams {
        look_ref: reader
            .reference(&["graphic.look"], "look", false)
            .map(|r| r.expr),
        ..GraphicParams::default()
    };
    if let Some(c) = reader.opt_list(&["graphic.character"]) {
        out.character = c;
    }
    out.signature = reader.text(&["graphic.signature"]);
    if let Some(n) = reader.opt_list(&["graphic.never"]) {
        out.never = n;
    }
    out.colour_strategy = reader.choice(
        &["graphic.colour-strategy"],
        &[
            "accent-highlight",
            "multi-series",
            "two-tone",
            "monochrome",
            "achromatic",
        ],
        &out.colour_strategy,
    );
    out.polarity = reader.opt_choice(&["graphic.polarity"], &["light", "dark"]);
    out.canvas_ground = reader.choice(
        &["graphic.canvas-ground"],
        &["transparent", "look-ground", "look-surface"],
        &out.canvas_ground,
    );
    out.mark_contrast_min = reader.number(
        &["graphic.mark-contrast-min"],
        Some("ratio"),
        Some(1.0),
        Some(21.0),
        out.mark_contrast_min,
    );
    out.title_align = reader.choice(
        &["graphic.title-align"],
        &["left", "centre", "center", "right", "none"],
        &out.title_align,
    );
    if out.title_align == "center" {
        out.title_align = "centre".to_owned();
    }
    out.source_line = reader.choice(
        &["graphic.source-line"],
        &["footer-left", "footer-split", "omitted"],
        &out.source_line,
    );
    out.number_format = reader.choice(
        &["graphic.number-format"],
        &["compact-si", "grouped", "plain", "scientific"],
        &out.number_format,
    );
    out.gridlines = reader.choice(
        &["graphic.gridlines"],
        &[
            "none",
            "value-axis",
            "category-axis",
            "both",
            "major-and-minor",
        ],
        &out.gridlines,
    );
    out.stroke_width_px = reader
        .opt_number(&["graphic.stroke-width"], Some("px"), Some(0.0), None)
        .unwrap_or(border_width_px);
    out.dash_style = reader.choice(
        &["graphic.dash-style"],
        &["solid", "dashed", "dotted", "dash-dot"],
        &out.dash_style,
    );
    out.fill_opacity = reader.number(
        &["graphic.fill-opacity"],
        Some("percent"),
        Some(0.0),
        Some(100.0),
        out.fill_opacity,
    );
    out.canvas_width_px = reader.uint(
        &["graphic.canvas-width"],
        Some("px"),
        Some(1),
        None,
        out.canvas_width_px,
    );
    out.aspect = reader.choice(
        &["graphic.aspect"],
        &["1:1", "4:3", "16:9", "3:2", "4:5", "9:16", "auto"],
        &out.aspect,
    );
    out.padding_px = reader.number(
        &["graphic.padding"],
        Some("px"),
        Some(0.0),
        None,
        out.padding_px,
    );
    out.element_gap_px = reader.number(
        &["graphic.element-gap"],
        Some("px"),
        Some(0.0),
        None,
        out.element_gap_px,
    );
    out
}
