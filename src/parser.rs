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

fn recipe_template_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    // Matches {{Recipe |...}} or {{Recipe\n|...}}
    // We use a non-greedy match for the content to avoid eating the whole page.
    RE.get_or_init(|| Regex::new(r"(?is)\{\{Recipe\s*(.*?)\}\}").unwrap())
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

/// Parse all recipes found in the wikitext.
/// This looks for:
/// 1. The main recipe in the Infobox (if any)
/// 2. Any standalone {{Recipe}} templates on the page
pub fn parse_all_recipes(item_name: &str, wikitext: &str) -> Vec<Recipe> {
    let mut recipes = Vec::new();

    // 1. Check Infobox
    if let Some(infobox_recipe) = extract_field(recipe_re(), wikitext) {
        if let Some(r) = parse_recipe_str(item_name, &infobox_recipe) {
            recipes.push(r);
        }
    }

    // 2. Check standalone {{Recipe}} templates
    for cap in recipe_template_re().captures_iter(wikitext) {
        let content = &cap[1];
        
        // Extract fields from the {{Recipe}} template
        let name = extract_template_field("name", content).unwrap_or_else(|| item_name.to_string());
        let ingredients_str = extract_template_field("ingredients", content);
        let outputs_str = extract_template_field("outputs", content);
        
        if let Some(ing_raw) = ingredients_str {
            // Reconstruct a recipe string for our existing parser
            let recipe_str = if let Some(out_raw) = outputs_str {
                format!("{} = {}", ing_raw, out_raw)
            } else {
                ing_raw
            };
            
            if let Some(r) = parse_recipe_str(&name, &recipe_str) {
                recipes.push(r);
            }
        }
    }

    recipes.extend(parse_wikitable_recipes(item_name, wikitext));
    recipes.extend(parse_inline_recipe_rows(item_name, wikitext));

    recipes
}

// ---------------------------------------------------------------------------
// Internal helpers
// ---------------------------------------------------------------------------

fn extract_template_field(field_name: &str, content: &str) -> Option<String> {
    let re = Regex::new(&format!(r"(?i)\|\s*{}\s*=\s*([^\n|}}]+)", field_name)).ok()?;
    let cap = re.captures(content)?;
    Some(cap.get(1)?.as_str().trim().to_owned())
}

fn parse_wikitable_recipes(item_name: &str, wikitext: &str) -> Vec<Recipe> {
    let mut recipes = Vec::new();
    let candidates = recipe_name_candidates(item_name);

    for line in wikitext.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('|') || !trimmed.contains("||") {
            continue;
        }

        let cells = split_top_level_cells(trimmed);
        if cells.len() < 3 {
            continue;
        }

        let process_cell_idx = cells
            .iter()
            .position(|cell| {
                process_cell_labels(cell).iter().any(|label| {
                    candidates
                        .iter()
                        .any(|candidate| label.eq_ignore_ascii_case(candidate))
                })
            });

        let Some(process_cell_idx) = process_cell_idx else {
            continue;
        };

        if process_cell_idx + 2 >= cells.len() {
            continue;
        }

        let ingredients = parse_icon_cell(&cells[process_cell_idx + 1]);
        let outputs = parse_icon_cell(&cells[process_cell_idx + 2]);
        if outputs.is_empty() {
            continue;
        }

        let mut crafting_time = 1.0;
        let mut real_ingredients = Vec::new();

        for ing in ingredients {
            if ing.name.eq_ignore_ascii_case("Time") {
                crafting_time = ing.amount;
            } else {
                real_ingredients.push(ing);
            }
        }

        recipes.push(Recipe {
            outputs,
            crafting_time,
            ingredients: real_ingredients,
            source_page: None,
            space_age: false,
        });
    }

    recipes
}

fn parse_inline_recipe_rows(item_name: &str, wikitext: &str) -> Vec<Recipe> {
    let mut recipes = Vec::new();

    for line in wikitext.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('|') || !trimmed.contains("Recipe:") || !trimmed.contains('→') {
            continue;
        }

        let cells = split_top_level_cells(trimmed);
        if cells.len() < 2 {
            continue;
        }

        let recipe_cell = &cells[1];
        let Some((input_cell, output_cell)) = recipe_cell.split_once('→') else {
            continue;
        };

        let mut crafting_time = 1.0;
        let mut ingredients = Vec::new();
        for ing in parse_icon_cell(input_cell) {
            if ing.name.eq_ignore_ascii_case("Time") {
                crafting_time = ing.amount;
            } else {
                ingredients.push(ing);
            }
        }

        let outputs = parse_icon_cell(output_cell);
        if outputs.is_empty() {
            continue;
        }

        recipes.push(Recipe {
            outputs,
            crafting_time,
            ingredients,
            source_page: None,
            space_age: false,
        });
    }

    // Inline recipe rows are mostly relevant for special pages like Barrel,
    // so avoid duplicating infobox recipes on ordinary item pages.
    if item_name == "Barrel" {
        recipes
    } else {
        Vec::new()
    }
}

fn recipe_name_candidates(item_name: &str) -> Vec<&str> {
    match item_name {
        "Heavy oil cracking to light oil" => vec![
            "Heavy oil cracking to light oil",
            "Heavy oil cracking",
        ],
        "Light oil cracking to petroleum gas" => vec![
            "Light oil cracking to petroleum gas",
            "Light oil cracking",
        ],
        _ => vec![item_name],
    }
}

fn split_top_level_cells(row: &str) -> Vec<String> {
    let chars: Vec<char> = row.chars().collect();
    let mut cells = Vec::new();
    let mut current = String::new();
    let mut template_depth = 0usize;
    let mut link_depth = 0usize;
    let mut i = 0usize;

    while i < chars.len() {
        if i + 1 < chars.len() && chars[i] == '{' && chars[i + 1] == '{' {
            template_depth += 1;
            current.push(chars[i]);
            current.push(chars[i + 1]);
            i += 2;
            continue;
        }

        if i + 1 < chars.len() && chars[i] == '}' && chars[i + 1] == '}' {
            template_depth = template_depth.saturating_sub(1);
            current.push(chars[i]);
            current.push(chars[i + 1]);
            i += 2;
            continue;
        }

        if i + 1 < chars.len() && chars[i] == '[' && chars[i + 1] == '[' {
            link_depth += 1;
            current.push(chars[i]);
            current.push(chars[i + 1]);
            i += 2;
            continue;
        }

        if i + 1 < chars.len() && chars[i] == ']' && chars[i + 1] == ']' {
            link_depth = link_depth.saturating_sub(1);
            current.push(chars[i]);
            current.push(chars[i + 1]);
            i += 2;
            continue;
        }

        if i + 1 < chars.len()
            && chars[i] == '|'
            && chars[i + 1] == '|'
            && template_depth == 0
            && link_depth == 0
        {
            let cell = current.trim().trim_start_matches('|').trim().to_owned();
            cells.push(cell);
            current.clear();
            i += 2;
            continue;
        }

        current.push(chars[i]);
        i += 1;
    }

    let tail = current.trim().trim_start_matches('|').trim().to_owned();
    if !tail.is_empty() {
        cells.push(tail);
    }

    cells
}

fn parse_icon_cell(cell: &str) -> Vec<Ingredient> {
    let mut ingredients = Vec::new();

    let re = Regex::new(r"(?i)\{\{(?:icon|imagelink)\|([^|}]+)(?:\|([^|}]+))?").unwrap();
    for cap in re.captures_iter(cell) {
        let Some(raw_name) = cap.get(1).map(|m| m.as_str().trim()) else {
            continue;
        };

        let amount = cap
            .get(2)
            .and_then(|m| m.as_str().trim().parse::<f64>().ok())
            .unwrap_or(1.0);

        let name = canonicalize_table_name(&cleanup_markup(raw_name));
        if name.is_empty() {
            continue;
        }

        ingredients.push(Ingredient { name, amount });
    }

    ingredients
}

fn cleanup_markup(s: &str) -> String {
    let mut text = Regex::new(r"\{\{[^{}]*\}\}")
        .unwrap()
        .replace_all(s, " ")
        .into_owned();

    text = Regex::new(r"\[\[([^|\]]+)\|([^\]]+)\]\]")
        .unwrap()
        .replace_all(&text, "$2")
        .into_owned();
    text = Regex::new(r"\[\[([^\]]+)\]\]")
        .unwrap()
        .replace_all(&text, "$1")
        .into_owned();
    text = text.replace("'''", " ");
    text = text.replace("''", " ");

    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn process_cell_labels(cell: &str) -> Vec<String> {
    let mut labels = Vec::new();

    let plain = cleanup_markup(cell);
    if !plain.is_empty() {
        labels.push(plain);
    }

    for ingredient in parse_icon_cell(cell) {
        if !ingredient.name.is_empty() {
            labels.push(ingredient.name);
        }
    }

    labels.sort();
    labels.dedup();
    labels
}

fn canonicalize_table_name(name: &str) -> String {
    match name.trim().to_ascii_lowercase().as_str() {
        "empty barrel" => "Barrel".to_owned(),
        "time" => "Time".to_owned(),
        "water" => "Water".to_owned(),
        "steam" => "Steam".to_owned(),
        "coal" => "Coal".to_owned(),
        "crude oil" => "Crude oil".to_owned(),
        "steel plate" => "Steel plate".to_owned(),
        "iron plate" => "Iron plate".to_owned(),
        "copper plate" => "Copper plate".to_owned(),
        "heavy oil" => "Heavy oil".to_owned(),
        "light oil" => "Light oil".to_owned(),
        "petroleum gas" => "Petroleum gas".to_owned(),
        "solid fuel" => "Solid fuel".to_owned(),
        other => {
            if other.is_empty() {
                String::new()
            } else {
                name.trim().to_owned()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_oil_processing_table_rows() {
        let wikitext = r#"
{|class="wikitable"
|-
| {{Icon|Basic oil processing||}} Basic oil processing || {{icon|time|5}} + {{Icon|Crude oil|100}} || {{Icon|Petroleum gas|45}} || {{Icon|Oil refinery}}
|-
| {{Icon|Heavy oil cracking||}} Heavy oil cracking || {{icon|time|2}} + {{Icon|Heavy oil|40}} + {{icon|water|30}} || {{Icon|Light oil|30}} || {{Icon|Chemical plant}}
|}
"#;

        let basic = parse_all_recipes("Basic oil processing", wikitext);
        assert_eq!(basic.len(), 1);
        assert_eq!(basic[0].crafting_time, 5.0);
        assert_eq!(basic[0].ingredients[0].name, "Crude oil");
        assert_eq!(basic[0].outputs[0].name, "Petroleum gas");

        let cracking = parse_all_recipes("Heavy oil cracking to light oil", wikitext);
        assert_eq!(cracking.len(), 1);
        assert_eq!(cracking[0].crafting_time, 2.0);
        assert_eq!(cracking[0].ingredients[0].name, "Heavy oil");
        assert_eq!(cracking[0].ingredients[1].name, "Water");
        assert_eq!(cracking[0].outputs[0].name, "Light oil");
    }

    #[test]
    fn parses_solid_fuel_table_rows_with_icon_only_process_name() {
        let wikitext = r#"
{| class="wikitable"
| {{Icon|Solid fuel from light oil||}} || {{icon|Light oil|10}} + {{icon|time|1}} || {{icon|Solid fuel|1}} || {{Icon|Chemical plant}}
|-
| {{Icon|Solid fuel from heavy oil||}} || {{icon|Heavy oil|20}} + {{icon|time|1}} || {{icon|Solid fuel|1}} || {{Icon|Chemical plant}}
|}
"#;

        let light = parse_all_recipes("Solid fuel from light oil", wikitext);
        assert_eq!(light.len(), 1);
        assert_eq!(light[0].ingredients[0].name, "Light oil");
        assert_eq!(light[0].outputs[0].name, "Solid fuel");

        let heavy = parse_all_recipes("Solid fuel from heavy oil", wikitext);
        assert_eq!(heavy.len(), 1);
        assert_eq!(heavy[0].ingredients[0].name, "Heavy oil");
        assert_eq!(heavy[0].outputs[0].name, "Solid fuel");
    }
}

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
        source_page: None,
        space_age: false,
    })
}

fn parse_entry(s: &str) -> Option<(String, f64)> {
    let s = s.trim();
    let comma = s.rfind(',')?;

    let mut name = s[..comma].trim().to_owned();
    if name.is_empty() { return None; }

    // Strip wiki links: [[Item]] -> Item, or [[Link|Item]] -> Item
    if name.starts_with("[[") && name.ends_with("]]") {
        let content = &name[2..name.len() - 2];
        if let Some(pipe_idx) = content.find('|') {
            name = content[pipe_idx + 1..].trim().to_owned();
        } else {
            name = content.trim().to_owned();
        }
    }

    let qty_raw = s[comma + 1..].trim();
    let qty_token = qty_raw.split_whitespace().next().unwrap_or(qty_raw);
    let amount: f64 = qty_token.parse().ok()?;

    if amount < 0.0 || !amount.is_finite() { return None; }

    Some((name, amount))
}
