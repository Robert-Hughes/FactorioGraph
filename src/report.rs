use crate::db::Database;
use std::fs::File;
use std::io::Write;

pub fn generate_html_report(db: &Database, file_path: &str) -> anyhow::Result<()> {
    let mut file = File::create(file_path)?;

    let total_recipes: usize = db.recipes.values().map(Vec::len).sum();
    let raw_count = db.items.keys().filter(|n| db.is_raw_resource(n)).count();
    let fluid_count = db.items.values().filter(|i| i.is_fluid()).count();
    
    // Calculate Tiers for layout
    let tiers = db.calculate_tiers();

    // Prepare Graph Data
    let mut elements = Vec::new();

    // Add Nodes
    for (name, item) in &db.items {
        let icon_path = item.image.as_ref()
            .map(|img| format!("icons/{}", img.replace(' ', "%20")))
            .unwrap_or_else(|| "".to_string());
        
        let tier = tiers.get(name).cloned().unwrap_or(0);
        
        elements.push(serde_json::json!({
            "data": {
                "id": name,
                "label": name,
                "image": icon_path,
                "hasImage": !icon_path.is_empty(),
                "tier": tier
            }
        }));
    }

    // Add Edges
    for (target_name, recipes) in &db.recipes {
        if !db.items.contains_key(target_name) { continue; }
        for recipe in recipes {
            for ing in &recipe.ingredients {
                if db.items.contains_key(&ing.name) {
                    elements.push(serde_json::json!({
                        "data": {
                            "source": ing.name,
                            "target": target_name
                        }
                    }));
                }
            }
        }
    }

    let elements_json = serde_json::to_string(&elements)?;

    writeln!(file, "<!DOCTYPE html>")?;
    writeln!(file, "<html lang=\"en\">")?;
    writeln!(file, "<head>")?;
    writeln!(file, "    <meta charset=\"UTF-8\">")?;
    writeln!(file, "    <meta name=\"viewport\" content=\"width=device-width, initial-scale=1.0\">")?;
    writeln!(file, "    <title>Factorio Recipe Report</title>")?;
    writeln!(file, "    <script src=\"https://cdnjs.cloudflare.com/ajax/libs/cytoscape/3.28.1/cytoscape.min.js\"></script>")?;
    writeln!(file, "    <script src=\"https://cdn.jsdelivr.net/npm/dagre@0.8.5/dist/dagre.min.js\"></script>")?;
    writeln!(file, "    <script src=\"https://cdn.jsdelivr.net/npm/cytoscape-dagre@2.5.0/cytoscape-dagre.min.js\"></script>")?;
    writeln!(file, "    <style>")?;
    writeln!(file, "        body {{ font-family: 'Segoe UI', Tahoma, Geneva, Verdana, sans-serif; line-height: 1.6; color: #ddd; max-width: 1600px; margin: 0 auto; padding: 20px; background-color: #1a1a1a; }}")?;
    writeln!(file, "        h1, h2, h3 {{ color: #e77e23; border-bottom: 2px solid #444; padding-bottom: 10px; }}")?;
    writeln!(file, "        .summary {{ display: grid; grid-template-columns: repeat(auto-fit, minmax(200px, 1fr)); gap: 20px; margin-bottom: 40px; }}")?;
    writeln!(file, "        .stat-card {{ background: #262626; padding: 20px; border-radius: 8px; box-shadow: 0 4px 10px rgba(0,0,0,0.3); text-align: center; border: 1px solid #333; }}")?;
    writeln!(file, "        .stat-card .value {{ font-size: 2em; font-weight: bold; color: #ff9f43; }}")?;
    writeln!(file, "        .stat-card .label {{ color: #aaa; text-transform: uppercase; font-size: 0.9em; }}")?;
    
    writeln!(file, "        #graph-container {{ width: 100%; height: 950px; background-color: #222; border: 1px solid #333; border-radius: 8px; margin-bottom: 40px; position: relative; overflow: hidden; }}")?;
    writeln!(file, "        #cy {{ width: 100%; height: 100%; }}")?;
    writeln!(file, "        .graph-controls {{ position: absolute; top: 15px; left: 15px; z-index: 10; background: rgba(38, 38, 38, 0.9); padding: 12px; border-radius: 6px; border: 1px solid #555; box-shadow: 0 2px 10px rgba(0,0,0,0.5); }}")?;
    writeln!(file, "        button {{ background: #e77e23; border: none; color: white; padding: 6px 12px; border-radius: 4px; cursor: pointer; font-size: 0.85em; font-weight: bold; }}")?;
    writeln!(file, "        button:hover {{ background: #d35400; }}")?;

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

    writeln!(file, "    <h2>Visual Recipe Graph</h2>")?;
    writeln!(file, "    <div id=\"graph-container\">")?;
    writeln!(file, "        <div class=\"graph-controls\">")?;
    writeln!(file, "            <button onclick=\"resetGraph()\">Reset View</button>")?;
    writeln!(file, "            <span style=\"font-size: 0.75em; color: #aaa; margin-left: 15px;\">Tier-Based Layout (Dagre) • Drag to pan • Scroll to zoom</span>")?;
    writeln!(file, "        </div>")?;
    writeln!(file, "        <div id=\"cy\"></div>")?;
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
                let outputs = r.outputs.iter()
                    .map(|out| format!("{} ×{}", out.name, out.amount))
                    .collect::<Vec<_>>()
                    .join(" + ");
                writeln!(file, "                    <li class=\"recipe-item\"><strong style=\"color: #e77e23;\">{}s:</strong> <span class=\"ingredient\">{}</span> → {}</li>", 
                    r.crafting_time, ingredients, outputs)?;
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

    writeln!(file, "    <script>")?;
    writeln!(file, "        const elements = {};", elements_json)?;
    
    writeln!(file, "        document.addEventListener('DOMContentLoaded', function() {{")?;
    writeln!(file, "            try {{")?;
    writeln!(file, "                window.cy = cytoscape({{")?;
    writeln!(file, "                    container: document.getElementById('cy'),")?;
    writeln!(file, "                    elements: elements,")?;
    writeln!(file, "                    style: [")?;
    writeln!(file, "                        {{ selector: 'node', style: {{")?;
    writeln!(file, "                            'label': 'data(label)',")?;
    writeln!(file, "                            'color': '#ddd',")?;
    writeln!(file, "                            'font-size': '10px',")?;
    writeln!(file, "                            'text-valign': 'bottom',")?;
    writeln!(file, "                            'text-halign': 'center',")?;
    writeln!(file, "                            'text-margin-y': '4px',")?;
    writeln!(file, "                            'background-color': '#444',")?;
    writeln!(file, "                            'width': '48px',")?;
    writeln!(file, "                            'height': '48px',")?;
    writeln!(file, "                            'shape': 'roundrectangle'")?;
    writeln!(file, "                        }} }},")?;
    writeln!(file, "                        {{ selector: 'node[?hasImage]', style: {{")?;
    writeln!(file, "                            'background-image': 'data(image)',")?;
    writeln!(file, "                            'background-fit': 'contain',")?;
    writeln!(file, "                            'background-opacity': 0")?;
    writeln!(file, "                        }} }},")?;
    writeln!(file, "                        {{ selector: 'edge', style: {{")?;
    writeln!(file, "                            'width': 1.5,")?;
    writeln!(file, "                            'line-color': '#555',")?;
    writeln!(file, "                            'target-arrow-color': '#555',")?;
    writeln!(file, "                            'target-arrow-shape': 'triangle',")?;
    writeln!(file, "                            'curve-style': 'bezier',")?;
    writeln!(file, "                            'opacity': 0.5")?;
    writeln!(file, "                        }} }},")?;
    writeln!(file, "                        {{ selector: 'node:selected', style: {{")?;
    writeln!(file, "                            'background-color': '#e77e23',")?;
    writeln!(file, "                            'border-width': 3,")?;
    writeln!(file, "                            'border-color': '#fff',")?;
    writeln!(file, "                            'width': '48px',")?;
    writeln!(file, "                            'height': '48px'")?;
    writeln!(file, "                        }} }},")?;
    writeln!(file, "                        {{ selector: 'edge.highlighted', style: {{")?;
    writeln!(file, "                            'line-color': '#ff9f43',")?;
    writeln!(file, "                            'target-arrow-color': '#ff9f43',")?;
    writeln!(file, "                            'width': 4,")?;
    writeln!(file, "                            'opacity': 1")?;
    writeln!(file, "                        }} }},")?;
    writeln!(file, "                        {{ selector: 'node.highlighted', style: {{")?;
    writeln!(file, "                            'border-width': 3,")?;
    writeln!(file, "                            'border-color': '#ff9f43',")?;
    writeln!(file, "                            'background-color': '#555',")?;
    writeln!(file, "                            'width': '48px',")?;
    writeln!(file, "                            'height': '48px'")?;
    writeln!(file, "                        }} }}")?;
    writeln!(file, "                    ],")?;
    writeln!(file, "                    layout: {{")?;
    writeln!(file, "                        name: 'dagre',")?;
    writeln!(file, "                        rankDir: 'LR',")?;
    writeln!(file, "                        nodeSep: 80,")?;
    writeln!(file, "                        rankSep: 300,")?;
    writeln!(file, "                        animate: false")?;
    writeln!(file, "                    }}")?;
    writeln!(file, "                }});")?;

    writeln!(file, "                cy.on('tap', 'node', function(e) {{")?;
    writeln!(file, "                    const node = e.target;")?;
    writeln!(file, "                    cy.elements().removeClass('highlighted');")?;
    writeln!(file, "                    node.neighborhood().addClass('highlighted');")?;
    writeln!(file, "                    node.addClass('highlighted');")?;
    writeln!(file, "                }});")?;
    writeln!(file, "            }} catch(err) {{")?;
    writeln!(file, "                console.error('Cytoscape Init Error:', err);")?;
    writeln!(file, "                document.getElementById('cy').innerHTML = '<div style=\"padding:20px; color: red;\">Graph Layout Error: ' + err.message + '</div>';")?;
    writeln!(file, "            }}")?;
    writeln!(file, "        }});")?;
    
    writeln!(file, "        function resetGraph() {{ if(window.cy) {{ window.cy.fit(); window.cy.center(); }} }}")?;
    writeln!(file, "    </script>")?;

    writeln!(file, "    <footer><p style=\"text-align: center; color: #666; margin-top: 50px;\">Generated on {}</p></footer>", 
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S"))?;
    writeln!(file, "</body>")?;
    writeln!(file, "</html>")?;

    Ok(())
}
