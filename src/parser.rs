//! Wikitext parser for Factorio wiki Infobox pages.
//!
//! Each Infobox page (e.g. `Infobox:Iron plate`) is a MediaWiki template call
//! that looks roughly like:
//!
//! ```text
//! {{Infobox
//! |prototype-type = item
//! |internal-name = iron-plate
//! |category = Intermediate products
//! |recipe = Time, 3.2 + Iron ore, 1
//! |producers = Furnace
//! ...
//! }}
//! ```
//!
//! The recipe field follows one of two forms:
//!
//! * Without explicit output (output is 1× the item the infobox belongs to):
//!   `Time, 3.2 + Iron ore, 1`
//! * With explicit output quantity (output ≠ 1, or output name differs):
//!   `Time, 1 + Coal, 1 + Petroleum gas, 20 = Plastic bar, 2`

use crate::db::{Ingredient, Recipe};
use regex::Regex;
use std::sync::OnceLock;

// ---------------------------------------------------------------------------
// Pre-compiled regexes (compiled once, reused across calls)
// ---------------------------------------------------------------------------

fn recipe_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?m)^\s*\|recipe\s*=\s*([^\n|}]+)").unwrap())
}

fn internal_name_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?m)^\s*\|internal-name\s*=\s*([^\n|}]+)").unwrap())
}

fn prototype_type_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?m)^\s*\|prototype-type\s*=\s*([^\n|}]+)").unwrap())
}

fn category_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?m)^\s*\|category\s*=\s*([^\n|}]+)").unwrap())
}

fn image_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?m)^\s*\|image\s*=\s*([^\n|}]+)").unwrap())
}

fn space_age_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?m)^\s*\|space-age\s*=\s*([^\n|}]+)").unwrap())
}

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

pub fn parse_internal_name(wikitext: &str) -> Option<String> {
    extract_field(internal_name_re(), wikitext)
}

pub fn parse_prototype_type(wikitext: &str) -> Option<String> {
    extract_field(prototype_type_re(), wikitext)
}

pub fn parse_category(wikitext: &str) -> Option<String> {
    extract_field(category_re(), wikitext)
}

pub fn parse_image(wikitext: &str) -> Option<String> {
    extract_field(image_re(), wikitext)
}

pub fn parse_space_age(wikitext: &str) -> bool {
    extract_field(space_age_re(), wikitext)
        .map(|v| v.eq_ignore_ascii_case("yes"))
        .unwrap_or(false)
}

pub fn parse_recipe(item_name: &str, wikitext: &str) -> Option<Recipe> {
    let raw = extract_field(recipe_re(), wikitext)?;
    parse_recipe_str(item_name, &raw)
}

// ---------------------------------------------------------------------------
// Internal helpers
// ---------------------------------------------------------------------------

fn extract_field(re: &Regex, wikitext: &str) -> Option<String> {
    let cap = re.captures(wikitext)?;
    let value = cap.get(1)?.as_str().trim().to_owned();
    if value.is_empty() {
        None
    } else {
        Some(value)
    }
}

// ---------------------------------------------------------------------------
// Recipe string parser
// ---------------------------------------------------------------------------

fn parse_recipe_str(item_name: &str, recipe_str: &str) -> Option<Recipe> {
    let (inputs_part, output_part) = match recipe_str.find('=') {
        Some(idx) => (&recipe_str[..idx], Some(recipe_str[idx + 1..].trim())),
        None => (recipe_str, None),
    };

    // Parse Outputs
    let outputs = match output_part {
        Some(out_str) if !out_str.is_empty() => {
            let mut outs = Vec::new();
            for part in out_str.split('+') {
                if let Some((name, amount)) = parse_entry(part.trim()) {
                    outs.push(Ingredient { name, amount });
                }
            }
            if outs.is_empty() {
                vec![Ingredient { name: item_name.to_owned(), amount: 1.0 }]
            } else {
                outs
            }
        }
        _ => vec![Ingredient { name: item_name.to_owned(), amount: 1.0 }],
    };

    let mut crafting_time: Option<f64> = None;
    let mut ingredients: Vec<Ingredient> = Vec::new();
    let mut had_parse_error = false;

    for raw_entry in inputs_part.split('+') {
        let entry = raw_entry.trim();
        if entry.is_empty() { continue; }

        match parse_entry(entry) {
            None => {
                eprintln!("  [parser] could not parse recipe entry {:?} for item {:?}", entry, item_name);
                had_parse_error = true;
            }
            Some((name, amount)) => {
                if name.eq_ignore_ascii_case("time") {
                    crafting_time = Some(amount);
                } else {
                    ingredients.push(Ingredient { name, amount });
                }
            }
        }
    }

    if ingredients.is_empty() && !had_parse_error {
        return None;
    }

    let crafting_time = crafting_time.unwrap_or(1.0);

    Some(Recipe {
        outputs,
        crafting_time,
        ingredients,
    })
}

fn parse_entry(s: &str) -> Option<(String, f64)> {
    let s = s.trim();
    let comma = s.rfind(',')?;

    let name = s[..comma].trim().to_owned();
    if name.is_empty() { return None; }

    let qty_raw = s[comma + 1..].trim();
    let qty_token = qty_raw.split_whitespace().next().unwrap_or(qty_raw);
    let amount: f64 = qty_token.parse().ok()?;

    if amount < 0.0 || !amount.is_finite() { return None; }

    Some((name, amount))
}
