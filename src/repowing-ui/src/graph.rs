use gpui_kit::{Bounds, IntoElement, PathBuilder, Styled, canvas, fill, point, px, rgb, size};
use repowing_core::model::Commit;

// Each active lane names the next commit expected on that line. Keep empty
// slots so that a merge doesn't shift unrelated lines on the next row.
#[derive(Clone)]
pub struct Row {
    lane: usize,
    columns: usize,
    incoming: bool,
    through: Vec<usize>,
    parents: Vec<usize>,
}

pub fn rows(commits: &[Commit]) -> Vec<Row> {
    let mut lanes: Vec<Option<&str>> = Vec::new();
    let mut result = Vec::with_capacity(commits.len());
    for commit in commits {
        let current = lanes.iter().position(|v| *v == Some(&commit.hash));
        let lane = current
            .or_else(|| lanes.iter().position(Option::is_none))
            .unwrap_or(lanes.len());
        if lane == lanes.len() {
            lanes.push(None);
        }
        lanes[lane] = None;
        let through = lanes
            .iter()
            .enumerate()
            .filter_map(|(i, v)| v.map(|_| i))
            .collect();
        let mut parents = Vec::new();
        for (index, parent) in commit.parents.iter().enumerate() {
            let dest = lanes
                .iter()
                .position(|v| *v == Some(parent))
                .unwrap_or_else(|| {
                    if index == 0 {
                        lane
                    } else {
                        lanes
                            .iter()
                            .position(Option::is_none)
                            .unwrap_or(lanes.len())
                    }
                });
            if dest == lanes.len() {
                lanes.push(None);
            }
            lanes[dest] = Some(parent);
            parents.push(dest);
        }
        result.push(Row {
            lane,
            columns: 0,
            through,
            incoming: current.is_some(),
            parents,
        });
    }
    // Every row must place a given lane at the same x, including wide merges.
    let columns = lanes.len().saturating_sub(1).max(4);
    for row in &mut result {
        row.columns = columns;
    }
    result
}

impl Row {
    pub fn draw(&self) -> impl IntoElement + use<> {
        let row = self.clone();
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let colors = [0xb58aff, 0x4fb9d8, 0x65bc89, 0xe7ac5c, 0xeb7da3];
                let color = |i: usize| rgb(colors[i % colors.len()]);
                let step = (f32::from(bounds.size.width) - 14.) / row.columns as f32;
                let at = |i: usize, y: f32| {
                    bounds.origin + point(px(7. + i as f32 * step), bounds.size.height * y)
                };
                let mut line = |a: usize, b: usize, start: f32, end: f32| {
                    let mut path = PathBuilder::stroke(px(1.6));
                    path.move_to(at(a, start));
                    path.cubic_bezier_to(at(b, end), at(a, end), at(b, start));
                    if let Ok(path) = path.build() {
                        window.paint_path(path, color(b));
                    }
                };
                for i in row.through {
                    line(i, i, 0., 1.);
                }
                if row.incoming {
                    line(row.lane, row.lane, 0., 0.5);
                }
                for dest in row.parents {
                    line(row.lane, dest, 0.5, 1.);
                }
                let origin = at(row.lane, 0.5) - point(px(4.), px(4.));
                window.paint_quad(
                    fill(Bounds::new(origin, size(px(8.), px(8.))), color(row.lane))
                        .corner_radii(px(4.)),
                );
            },
        )
        .w(px(68.))
        .h_full()
        .flex_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn commit(hash: &str, parents: &[&str]) -> Commit {
        Commit {
            hash: hash.into(),
            parents: parents.iter().map(|s| s.to_string()).collect(),
            author: String::new(),
            email: String::new(),
            date: String::new(),
            subject: String::new(),
            refs: vec![],
        }
    }

    #[test]
    fn merge_lanes_converge_on_the_shared_parent() {
        let graph = rows(&[
            commit("merge", &["a", "b"]),
            commit("a", &["base"]),
            commit("b", &["base"]),
            commit("base", &[]),
        ]);
        assert_eq!(graph[0].parents, [0, 1]);
        assert_eq!(graph[1].through, [1]);
        assert_eq!(graph[2].parents, [0]);
        assert!(graph[3].incoming);
        assert!(graph[3].through.is_empty());
    }
}
