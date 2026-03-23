//! Factorio recipe fetcher – entry point.

mod db;
mod parser;
mod wiki;
mod report;

use db::{Database, Item};
use wiki::WikiClient;
use std::path::Path;
use std::fs;

/// Categories to scrape.
const CATEGORIES: &[&str] = &[
    "Category:Intermediate_products",
    "Category:Logistics",
    "Category:Production",
    "Category:Combat",
    "Category:Equipment",
    "Category:Tool",
    "Category:Capsule",
    "Category:Fluids",
];

const EXTRA_PAGES: &[&str] = &[
    "Oil refinery",
    "Basic oil processing",
    "Advanced oil processing",
    "Coal liquefaction",
    "Heavy oil cracking to light oil",
    "Light oil cracking to petroleum gas",
    "Solid fuel from heavy oil",
    "Solid fuel from light oil",
    "Solid fuel from petroleum gas",
    "Lubricant",
    "Uranium processing",
    "Kovarex enrichment process",
    "Nuclear fuel reprocessing",
];

const PROCESS_PAGES: &[&str] = &[
    "Basic oil processing",
    "Advanced oil processing",
    "Coal liquefaction",
    "Heavy oil cracking to light oil",
    "Light oil cracking to petroleum gas",
    "Solid fuel from heavy oil",
    "Solid fuel from light oil",
    "Solid fuel from petroleum gas",
    "Uranium processing",
    "Kovarex enrichment process",
    "Nuclear fuel reprocessing",
];

const CACHE_FILE: &str = "factorio_db.json";
const REPORT_FILE: &str = "report.html";
const ICONS_DIR: &str = "icons";

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let force_refresh = args.iter().any(|arg| arg == "--refresh");
    let include_space_age = args.iter().any(|arg| arg == "--include-space-age");

    println!("━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━");
    println!("  Factorio Recipe Fetcher");
    println!("━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━");
    println!();

    let mut db: Database;

    if !force_refresh && Path::new(CACHE_FILE).exists() {
        println!("▶ Loading database from local cache ({}) …", CACHE_FILE);
        let cache_content = fs::read_to_string(CACHE_FILE)?;
        db = serde_json::from_str(&cache_content)?;
        println!("  Successfully loaded {} items and {} recipes.", db.items.len(), db.recipes.len());
        println!();
    } else {
        if force_refresh {
            println!("▶ Refresh requested – re-fetching data from wiki …");
        } else {
            println!("▶ No cache found – fetching data from wiki …");
        }
        db = fetch_from_wiki().await?;
        
        println!("▶ Saving database to cache …");
        let json = serde_json::to_string_pretty(&db)?;
        fs::write(CACHE_FILE, json)?;
        println!("  Saved to {}.", CACHE_FILE);
        println!();
    }

    if !include_space_age {
        println!("▶ Filtering to base-game items only …");
        let sa_items: std::collections::HashSet<String> = db.items.values()
            .filter(|i| i.space_age)
            .map(|i| i.name.clone())
            .collect();
        
        for name in &sa_items {
            db.items.remove(name);
        }
        
        // Remove recipes for SA items, and recipes that depend on SA items
        db.recipes.retain(|output_name, recipes| {
            if sa_items.contains(output_name) {
                return false;
            }
            
            // Filter individual recipes for base-game items
            recipes.retain(|recipe| {
                recipe.ingredients.iter().all(|ing| !sa_items.contains(&ing.name))
            });
            
            // Keep the item entry only if it still has at least one valid recipe
            !recipes.is_empty()
        });

        println!("  Removed {} Space Age item(s) and their specific recipes.", sa_items.len());
        println!();
    } else {
        println!("â–¶ Including Space Age items and recipes â€¦");
        println!();
    }

    // Results
    db.print_summary();

    println!("▶ Generating HTML report …");
    report::generate_html_report(&db, REPORT_FILE)?;
    println!("  Report generated: {}", REPORT_FILE);
    println!();

    Ok(())
}

async fn fetch_from_wiki() -> anyhow::Result<Database> {
    let client = WikiClient::new();
    let mut db = Database::new();

    // Ensure icons directory exists
    if !Path::new(ICONS_DIR).exists() {
        fs::create_dir_all(ICONS_DIR)?;
    }

    // -----------------------------------------------------------------------
    // Step 1 – Discover all item names from the wiki categories.
    // -----------------------------------------------------------------------
    println!("▶ Step 1/3 – Discovering items from wiki categories …");

    let mut all_item_names: Vec<String> = Vec::new();

    for &category in CATEGORIES {
        println!("  Querying {category} …");
        let members = client
            .get_category_members(category)
            .await
            .map_err(|e| anyhow::anyhow!("Failed to fetch {category}: {e}"))?;

        println!("  → found {} item(s)", members.len());
        all_item_names.extend(members);
    }

    // Add extra process pages explicitly
    for &page in EXTRA_PAGES {
        all_item_names.push(page.to_owned());
    }

    // Deduplicate in case the same item appears in multiple categories.
    all_item_names.sort();
    all_item_names.dedup();

    println!("  Total unique items to process: {}", all_item_names.len());
    println!();

    // -----------------------------------------------------------------------
    // Step 2 – Fetch all Infobox wikitext pages in batches.
    // -----------------------------------------------------------------------
    println!("▶ Step 2/3 – Fetching Infobox wikitext pages …");

    let item_refs: Vec<&str> = all_item_names.iter().map(String::as_str).collect();
    let wikitexts = client
        .get_infobox_wikitexts(&item_refs)
        .await
        .map_err(|e| anyhow::anyhow!("Failed to fetch infoboxes: {e}"))?;

    let missing_names: Vec<&str> = all_item_names
        .iter()
        .filter(|n| !wikitexts.contains_key(n.as_str()))
        .map(String::as_str)
        .collect();

    let page_wikitexts = if missing_names.is_empty() {
        std::collections::HashMap::new()
    } else {
        println!(
            "  Fetching regular wiki pages for {} item(s) without infobox pages ...",
            missing_names.len()
        );
        client
            .get_page_wikitexts(&missing_names)
            .await
            .map_err(|e| anyhow::anyhow!("Failed to fetch fallback pages: {e}"))?
    };

    println!(
        "  Successfully retrieved {} infobox page(s) and {} fallback page(s)",
        wikitexts.len(),
        page_wikitexts.len()
    );

    let missing_infobox_count = all_item_names
        .iter()
        .filter(|n| !wikitexts.contains_key(n.as_str()) && !page_wikitexts.contains_key(n.as_str()))
        .count();

    if missing_infobox_count > 0 {
        println!(
            "  ⚠  {missing_infobox_count} item(s) had no corresponding Infobox page on the wiki \
             (these will be tracked as name-only entries)"
        );
    }
    println!();

    // -----------------------------------------------------------------------
    // Step 3 – Parse every infobox, download icons, and populate the database.
    // -----------------------------------------------------------------------
    println!("▶ Step 3/3 – Parsing infoboxes and downloading icons …");

    for item_name in &all_item_names {
        let wikitext = wikitexts
            .get(item_name.as_str())
            .or_else(|| page_wikitexts.get(item_name.as_str()));

        match wikitext {
            None => {
                if is_process_page(item_name) {
                    continue;
                }

                db.add_item(Item {
                    name: item_name.clone(),
                    internal_name: None,
                    prototype_type: None,
                    category: None,
                    image: None,
                    space_age: false,
                });
            }

            Some(wikitext) => {
                let internal_name = parser::parse_internal_name(wikitext);
                let prototype_type = parser::parse_prototype_type(wikitext);
                let category = parser::parse_category(wikitext);
                let space_age = parser::parse_space_age(wikitext);
                
                // Determine icon filename:
                let mut found_filename = None;
                let variants = vec![
                    format!("{}.png", item_name),
                    format!("{}.png", item_name.replace(' ', "_")),
                    format!("{}.png", internal_name.as_deref().unwrap_or("")),
                ];

                for variant in variants {
                    if variant.len() < 5 { continue; } // skip empty/too short
                    let dest_path = Path::new(ICONS_DIR).join(&variant);
                    if dest_path.exists() {
                        found_filename = Some(variant);
                        break;
                    }
                    if let Ok(Some(url)) = client.get_image_url(&variant).await {
                        println!("  Downloading icon for {} ({}) …", item_name, variant);
                        let _ = client.download_image(&url, &dest_path).await;
                        found_filename = Some(variant);
                        break;
                    }
                }

                if found_filename.is_none() {
                    if let Some(wikitext_image) = parser::parse_image(wikitext) {
                        let f = if !wikitext_image.contains('.') {
                            format!("{}.png", wikitext_image)
                        } else {
                            wikitext_image
                        };
                        let dest_path = Path::new(ICONS_DIR).join(&f);
                        if !dest_path.exists() {
                            if let Ok(Some(url)) = client.get_image_url(&f).await {
                                println!("  Downloading alternate image for {} …", item_name);
                                let _ = client.download_image(&url, &dest_path).await;
                            }
                        }
                        found_filename = Some(f);
                    }
                }

                if !is_process_page(item_name) {
                    db.add_item(Item {
                        name: item_name.clone(),
                        internal_name,
                        prototype_type,
                        category,
                        image: found_filename,
                        space_age,
                    });
                }

                for recipe in parser::parse_all_recipes(item_name, wikitext) {
                    db.add_recipe(recipe);
                }
            }
        }
    }

    Ok(db)
}

fn is_process_page(item_name: &str) -> bool {
    PROCESS_PAGES.contains(&item_name)
}
