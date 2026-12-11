use std::collections::HashMap;

#[derive(Debug, Clone, Default)]
pub struct SkinRegion {
    pub sections: HashMap<String, Vec<(i32, i32)>>,
}

impl SkinRegion {
    pub fn parse(text: &str) -> Self {
        let mut sections = HashMap::new();
        let mut current = String::new();

        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('[') && line.ends_with(']') {
                current = line[1..line.len() - 1].to_string();
                sections.entry(current.clone()).or_default();
                continue;
            }
            if line.starts_with("PointList=") {
                let points_str = line.trim_start_matches("PointList=").trim();
                let points: Vec<(i32, i32)> = points_str
                    .split(',')
                    .filter_map(|s| s.trim().parse::<i32>().ok())
                    .collect::<Vec<_>>()
                    .chunks(2)
                    .filter_map(|c| {
                        if c.len() == 2 {
                            Some((c[0], c[1]))
                        } else {
                            None
                        }
                    })
                    .collect();
                if !current.is_empty() {
                    sections.insert(current.clone(), points);
                }
            }
        }

        Self { sections }
    }

    pub fn contains(&self, section: &str, x: i32, y: i32) -> bool {
        let Some(points) = self.sections.get(section) else {
            return true;
        };
        if points.len() < 3 {
            return true;
        }
        point_in_polygon(x, y, points)
    }
}

fn point_in_polygon(x: i32, y: i32, polygon: &[(i32, i32)]) -> bool {
    let mut inside = false;
    let mut j = polygon.len() - 1;
    for i in 0..polygon.len() {
        let (xi, yi) = polygon[i];
        let (xj, yj) = polygon[j];
        if ((yi > y) != (yj > y)) && (x < (xj - xi) * (y - yi) / (yj - yi + 1) + xi) {
            inside = !inside;
        }
        j = i;
    }
    inside
}
