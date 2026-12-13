//! Minimal terminal screen model (v1): tracks dimensions, cursor and a grid of cells.
//! Handles printable chars, '\\r', '\\n' and basic backspace. Full VT/ANSI emulation is out of scope.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    pub ch: char,
}

impl Default for Cell {
    fn default() -> Self {
        Cell { ch: ' ' }
    }
}

pub struct ScreenModel {
    pub cols: usize,
    pub rows: usize,
    cells: Vec<Cell>,
    pub cursor_row: usize,
    pub cursor_col: usize,
}

impl ScreenModel {
    pub fn new(cols: usize, rows: usize) -> Self {
        let cols = cols.max(1);
        let rows = rows.max(1);
        ScreenModel {
            cols,
            rows,
            cells: vec![Cell::default(); cols * rows],
            cursor_row: 0,
            cursor_col: 0,
        }
    }

    pub fn write(&mut self, data: &str) {
        for ch in data.chars() {
            match ch {
                '\r' => self.cursor_col = 0,
                '\n' => {
                    self.cursor_col = 0;
                    if self.cursor_row + 1 < self.rows {
                        self.cursor_row += 1;
                    } else {
                        // scroll: drop top row
                        for r in 1..self.rows {
                            for c in 0..self.cols {
                                self.cells[(r - 1) * self.cols + c] =
                                    self.cells[r * self.cols + c].clone();
                            }
                        }
                        for c in 0..self.cols {
                            self.cells[(self.rows - 1) * self.cols + c] = Cell::default();
                        }
                    }
                }
                '\x08' => {
                    if self.cursor_col > 0 {
                        self.cursor_col -= 1;
                    }
                }
                c if !c.is_control() => {
                    if self.cursor_col >= self.cols {
                        self.cursor_col = 0;
                        if self.cursor_row + 1 < self.rows {
                            self.cursor_row += 1;
                        }
                    }
                    self.cells[self.cursor_row * self.cols + self.cursor_col] = Cell { ch: c };
                    self.cursor_col += 1;
                }
                _ => {}
            }
        }
    }

    pub fn snapshot(&self) -> String {
        let mut out = String::new();
        for r in 0..self.rows {
            for c in 0..self.cols {
                out.push(self.cells[r * self.cols + c].ch);
            }
            if r + 1 < self.rows {
                out.push('\n');
            }
        }
        out
    }

    pub fn resize(&mut self, cols: usize, rows: usize) {
        let cols = cols.max(1);
        let rows = rows.max(1);
        if cols == self.cols && rows == self.rows {
            return;
        }
        let mut new_cells = vec![Cell::default(); cols * rows];
        for r in 0..rows.min(self.rows) {
            for c in 0..cols.min(self.cols) {
                new_cells[r * cols + c] = self.cells[r * self.cols + c].clone();
            }
        }
        self.cells = new_cells;
        self.cols = cols;
        self.rows = rows;
        self.cursor_row = self.cursor_row.min(rows - 1);
        self.cursor_col = self.cursor_col.min(cols - 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_and_snapshots() {
        let mut m = ScreenModel::new(5, 2);
        m.write("hi");
        assert!(m.snapshot().starts_with("hi   "));
    }

    #[test]
    fn newline_scrolls() {
        let mut m = ScreenModel::new(4, 2);
        m.write("ab\ncd\nef");
        let snap = m.snapshot();
        assert!(snap.contains("cd"));
        assert!(snap.contains("ef"));
    }

    #[test]
    fn resize_preserves() {
        let mut m = ScreenModel::new(3, 2);
        m.write("abc");
        m.resize(5, 2);
        assert!(m.snapshot().starts_with("abc  "));
    }
}
