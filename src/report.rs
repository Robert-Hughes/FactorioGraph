use crate::db::Database;
use std::fs::File;
use std::io::Write;

pub fn generate_html_report(db: &Database, file_path: &str) -> anyhow::Result<()> {
    let mut file = File::create(file_path)?;

    let total_recipes: usize = db.recipes.values().map(Vec::len).sum();
    let raw_count = db.items.keys().filter(|n| db.is_raw_resource(n)).count();
    let fluid_count = db.items.values().filter(|i| i.is_fluid()).count();

    writeln!(file, "<!DOCTYPE html>")?;
    writeln!(file, "<html lang=\"en\">")?;
    writeln!(file, "<head>")?;
    writeln!(file, "    <meta charset=\"UTF-8\">")?;
    writeln!(file, "    <meta name=\"viewport\" content=\"width=device-width, initial-scale=1.0\">")?;
    writeln!(file, "    <title>Factorio Recipe Report</title>")?;
    writeln!(file, "    <style>")?;
    writeln!(file, "        body {{ font-family: 'Segoe UI', Tahoma, Geneva, Verdana, sans-serif; line-height: 1.6; color: #ddd; max-width: 1200px; margin: 0 auto; padding: 20px; background-color: #1a1a1a; }}")?;
    writeln!(file, "        h1, h2, h3 {{ color: #e77e23; border-bottom: 2px solid #444; padding-bottom: 10px; }}")?;
    writeln!(file, "        .summary {{ display: grid; grid-template-columns: repeat(auto-fit, minmax(200px, 1fr)); gap: 20px; margin-bottom: 40px; }}")?;
    writeln!(file, "        .stat-card {{ background: #262626; padding: 20px; border-radius: 8px; box-shadow: 0 4px 10px rgba(0,0,0,0.3); text-align: center; border: 1px solid #333; }}")?;
    writeln!(file, "        .stat-card .value {{ font-size: 2em; font-weight: bold; color: #ff9f43; }}")?;
    writeln!(file, "        .stat-card .label {{ color: #aaa; text-transform: uppercase; font-size: 0.9em; }}")?;
    writeln!(file, "        table {{ width: 100%; border-collapse: collapse; margin-bottom: 40px; background: #262626; box-shadow: 0 4px 10px rgba(0,0,0,0.3); border-radius: 8px; overflow: hidden; border: 1px solid #333; }}")?;
    writeln!(file, "        th, td {{ padding: 12px 15px; text-align: left; border-bottom: 1px solid #333; }}")?;
    writeln!(file, "        th {{ background-color: #333; color: #e77e23; }}")?;
    writeln!(file, "        tr:hover {{ background-color: #2d2d2d; }}")?;
    writeln!(file, "        .badge {{ display: inline-block; padding: 2px 8px; border-radius: 4px; font-size: 0.85em; font-weight: bold; }}")?;
    writeln!(file, "        .badge-fluid {{ background-color: #1d4e89; color: #fff; }}")?;
    writeln!(file, "        .badge-item {{ background-color: #555; color: #fff; }}")?;
    writeln!(file, "        .recipe-list {{ list-style: none; padding: 0; margin: 0; }}")?;
    writeln!(file, "        .recipe-item {{ margin-bottom: 5px; font-size: 0.9em; color: #bbb; }}")?;
    writeln!(file, "        .ingredient {{ color: #888; }}")?;
    writeln!(file, "        .item-icon {{ width: 32px; height: 32px; vertical-align: middle; object-fit: contain; }}")?;
    writeln!(file, "        .missing {{ background: #3d3110; padding: 20px; border-left: 5px solid #ffc107; border-radius: 4px; color: #ddd; }}")?;
    writeln!(file, "        code {{ background-color: #333; padding: 2px 4px; border-radius: 3px; color: #ff9f43; }}")?;
    writeln!(file, "    </style>")?;
    writeln!(file, "</head>")?;
    writeln!(file, "<body>")?;
    writeln!(file, "    <h1>Factorio Recipe Report</h1>")?;

    writeln!(file, "    <div class=\"summary\">")?;
    writeln!(file, "        <div class=\"stat-card\"><div class=\"value\">{}</div><div class=\"label\">Items Tracked</div></div>", db.items.len())?;
    writeln!(file, "        <div class=\"stat-card\"><div class=\"value\">{}</div><div class=\"label\">Fluids</div></div>", fluid_count)?;
    writeln!(file, "        <div class=\"stat-card\"><div class=\"value\">{}</div><div class=\"label\">Raw Resources</div></div>", raw_count)?;
    writeln!(file, "        <div class=\"stat-card\"><div class=\"value\">{}</div><div class=\"label\">Total Recipes</div></div>", total_recipes)?;
    writeln!(file, "    </div>")?;

    writeln!(file, "    <h2>Items & Recipes</h2>")?;
    writeln!(file, "    <table>")?;
    writeln!(file, "        <thead><tr><th>Icon</th><th>Name</th><th>Type</th><th>Internal Name</th><th>Recipes</th></tr></thead>")?;
    writeln!(file, "        <tbody>")?;

    let mut item_names: Vec<&String> = db.items.keys().collect();
    item_names.sort();

    for name in item_names {
        let item = &db.items[name];
        let recipes = db.recipes.get(name);
        let type_class = if item.is_fluid() { "badge-fluid" } else { "badge-item" };
        let type_label = item.prototype_type.as_deref().unwrap_or("unknown");

        writeln!(file, "        <tr>")?;
        
        // Icon column
        writeln!(file, "            <td style=\"text-align: center; background-color: #222;\">")?;
        if let Some(ref icon_file) = item.image {
            writeln!(file, "                <img src=\"icons/{}\" alt=\"{}\" class=\"item-icon\">", icon_file, name)?;
        } else {
            writeln!(file, "                <span style=\"color: #666; font-size: 0.8em;\">No Icon</span>")?;
        }
        writeln!(file, "            </td>")?;

        writeln!(file, "            <td><strong style=\"color: #fff;\">{}</strong></td>", name)?;
        writeln!(file, "            <td><span class=\"badge {}\">{}</span></td>", type_class, type_label)?;
        writeln!(file, "            <td><code>{}</code></td>", item.internal_name.as_deref().unwrap_or("-"))?;
        writeln!(file, "            <td>")?;

        if let Some(r_list) = recipes {
            writeln!(file, "                <ul class=\"recipe-list\">")?;
            for r in r_list {
                let ingredients = r.ingredients.iter()
                    .map(|ing| format!("{} ×{}", ing.name, ing.amount))
                    .collect::<Vec<_>>()
                    .join(", ");
                writeln!(file, "                    <li class=\"recipe-item\"><strong style=\"color: #e77e23;\">{}s:</strong> <span class=\"ingredient\">{}</span> → {} ×{}</li>", 
                    r.crafting_time, ingredients, r.output, r.output_amount)?;
            }
            writeln!(file, "                </ul>")?;
        } else {
            writeln!(file, "                <em style=\"color: #666;\">Raw Resource</em>")?;
        }

        writeln!(file, "            </td>")?;
        writeln!(file, "        </tr>")?;
    }

    writeln!(file, "        </tbody>")?;
    writeln!(file, "    </table>")?;

    let missing = db.missing_items();
    if !missing.is_empty() {
        writeln!(file, "    <div class=\"missing\">")?;
        writeln!(file, "        <h3>Missing Dependencies ({})</h3>", missing.len())?;
        writeln!(file, "        <p>The following items are used as ingredients but were not found in the scraped categories (typically buildings or machines):</p>")?;
        writeln!(file, "        <p>{}</p>", missing.join(", "))?;
        writeln!(file, "    </div>")?;
    }

    writeln!(file, "    <footer><p style=\"text-align: center; color: #666; margin-top: 50px;\">Generated on {}</p></footer>", 
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S"))?;
    writeln!(file, "</body>")?;
    writeln!(file, "</html>")?;

    Ok(())
}
