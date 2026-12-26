// Where each listed item sits inside the scrolling area, for the details list
// and the icon views, with or without group headings. Drawing, clicking, box
// selection and arrow keys all read the same positions.

// x, y, width, height, measured from the top of the content.
pub type Rect = [i32; 4];

#[derive(Default)]
pub struct Flow {
    pub items: Vec<Rect>,
    pub headers: Vec<(Rect, String)>,
    pub height: i32,
}

pub struct Shape {
    pub width: i32,
    // A grid cell, or a whole row when `grid` is false.
    pub cell: (i32, i32),
    pub heading: i32,
    pub grid: bool,
}

pub fn flow(count: usize, groups: &[(usize, String)], shape: &Shape) -> Flow {
    let (cell_w, cell_h) = (shape.cell.0.max(1), shape.cell.1);
    let per_row = if shape.grid {
        (shape.width / cell_w).max(1)
    } else {
        1
    };
    let width = if shape.grid { cell_w } else { shape.width };
    let mut out = Flow::default();
    let (mut y, mut column) = (0, 0);
    let mut groups = groups.iter().peekable();
    for i in 0..count {
        if let Some((_, label)) = groups.next_if(|g| g.0 == i) {
            if column > 0 {
                y += cell_h;
                column = 0;
            }
            out.headers
                .push(([0, y, shape.width, shape.heading], label.clone()));
            y += shape.heading;
        }
        out.items.push([column * cell_w, y, width, cell_h]);
        column += 1;
        if column == per_row {
            column = 0;
            y += cell_h;
        }
    }
    out.height = if column > 0 { y + cell_h } else { y };
    out
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Toward {
    Left,
    Right,
    Up,
    Down,
}

impl Flow {
    // The item an arrow key moves to.
    pub fn neighbour(&self, from: usize, toward: Toward) -> usize {
        let Some(&[x, y, ..]) = self.items.get(from) else {
            return 0;
        };
        let last = self.items.len() - 1;
        let row = match toward {
            Toward::Left => return from.saturating_sub(1),
            Toward::Right => return (from + 1).min(last),
            Toward::Up => self.items.iter().map(|r| r[1]).filter(|&v| v < y).max(),
            Toward::Down => self.items.iter().map(|r| r[1]).filter(|&v| v > y).min(),
        };
        row.and_then(|row| self.nearest(x, row)).unwrap_or(from)
    }
    // The item in the closest row to a height, and closest across in that row.
    pub fn nearest(&self, x: i32, y: i32) -> Option<usize> {
        (0..self.items.len()).min_by_key(|&i| {
            let r = self.items[i];
            ((r[1] - y).abs(), (r[0] - x).abs())
        })
    }
    pub fn page(&self, from: usize, height: i32, down: bool) -> usize {
        let Some(&[x, y, _, h]) = self.items.get(from) else {
            return 0;
        };
        let step = (height - h).max(h);
        self.nearest(x, if down { y + step } else { y - step })
            .unwrap_or(from)
    }
    // Every item a box touches.
    pub fn touching(&self, area: Rect) -> Vec<usize> {
        let [ax, ay, aw, ah] = area;
        (0..self.items.len())
            .filter(|&i| {
                let [x, y, w, h] = self.items[i];
                x < ax + aw && ax < x + w && y < ay + ah && ay < y + h
            })
            .collect()
    }
    pub fn at(&self, x: i32, y: i32) -> Option<usize> {
        self.touching([x, y, 1, 1]).first().copied()
    }
    // How far to scroll so that an item is wholly in view.
    pub fn reveal(&self, at: usize, scroll: i32, height: i32) -> i32 {
        let Some(&[_, y, _, h]) = self.items.get(at) else {
            return scroll;
        };
        // Bring a group's heading along with its first row.
        let top = self
            .headers
            .iter()
            .find(|g| g.0[1] + g.0[3] == y)
            .map_or(y, |g| g.0[1]);
        if top < scroll {
            top
        } else if y + h > scroll + height {
            y + h - height
        } else {
            scroll
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn grid(count: usize, groups: &[(usize, String)]) -> Flow {
        flow(
            count,
            groups,
            &Shape {
                width: 350,
                cell: (100, 100),
                heading: 20,
                grid: true,
            },
        )
    }

    #[test]
    fn a_grid_wraps_and_a_group_starts_a_new_row() {
        let f = grid(5, &[(0, "A".into()), (2, "B".into())]);
        assert_eq!(f.items[1], [100, 20, 100, 100]);
        assert_eq!(f.items[2], [0, 140, 100, 100]);
        assert_eq!(f.headers[1].0, [0, 120, 350, 20]);
        assert_eq!(f.height, 240);
    }

    #[test]
    fn arrows_move_by_what_is_next_on_screen() {
        let f = grid(8, &[]);
        assert_eq!(f.neighbour(1, Toward::Down), 4);
        assert_eq!(f.neighbour(4, Toward::Up), 1);
        assert_eq!(f.neighbour(5, Toward::Down), 7);
        assert_eq!(f.neighbour(0, Toward::Up), 0);
        assert_eq!(f.neighbour(7, Toward::Right), 7);
    }

    #[test]
    fn a_box_takes_what_it_touches_and_scrolling_follows() {
        let f = grid(8, &[]);
        assert_eq!(f.touching([90, 90, 20, 20]), [0, 1, 3, 4]);
        assert_eq!(f.at(250, 50), Some(2));
        assert_eq!(f.at(320, 50), None);
        assert_eq!(f.reveal(7, 0, 150), 150);
        assert_eq!(f.reveal(0, 150, 150), 0);
        assert_eq!(f.reveal(3, 90, 150), 90);
    }
}
