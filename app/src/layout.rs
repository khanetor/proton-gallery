//! Works out where photos go in the grid.

use std::{ops::Range, rc::Rc};

use gpui_kit::{Pixels, SharedString, Size, px, size};

pub const GAP: Pixels = px(4.);
const MONTH_HEIGHT: Pixels = px(60.);
const MONTHS: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September",
    "October", "November", "December",
];

fn month_name(day: &str) -> &'static str {
    let number = day[5..7].parse::<usize>().unwrap_or(0);
    MONTHS.get(number.wrapping_sub(1)).copied().unwrap_or("")
}

/// `2007-06-01` as `1 June 2007`.
pub fn date_text(day: &str) -> String {
    format!("{} {} {}", day[8..].trim_start_matches('0'), month_name(day), &day[..4])
}

/// Two days, oldest first, as one text.
pub fn range_text(oldest: &str, newest: &str) -> String {
    if oldest == newest { date_text(oldest) } else { format!("{} to {}", date_text(oldest), date_text(newest)) }
}

/// Ranges are positions among the photos shown.
#[derive(Debug, PartialEq)]
pub enum Row {
    Month { label: SharedString, photos: Range<usize> },
    Photos(Range<usize>),
}

impl Row {
    pub fn photos(&self) -> &Range<usize> {
        match self {
            Row::Month { photos, .. } | Row::Photos(photos) => photos,
        }
    }
}

#[derive(Default)]
pub struct Layout {
    pub rows: Vec<Row>,
    pub sizes: Rc<Vec<Size<Pixels>>>,
    /// Where each row starts.
    pub tops: Vec<Pixels>,
    pub height: Pixels,
    pub tile: Pixels,
    /// Each year with its first row.
    pub years: Vec<(SharedString, usize)>,
}

impl Layout {
    /// Splits photos, newest first, into months and rows of square tiles that fill `width`.
    /// Tiles come out close to `target` in size.
    pub fn new<'a>(days: impl Iterator<Item = &'a str>, width: Pixels, target: Pixels) -> Self {
        let columns = ((width + GAP) / (target + GAP)).round().max(1.) as usize;
        let tile = ((width + GAP) / columns as f32 - GAP).floor();

        let days: Vec<&str> = days.collect();
        let mut layout = Self { tile, ..Self::default() };
        let mut start = 0;
        for month in days.chunk_by(|a, b| a[..7] == b[..7]) {
            let end = start + month.len();
            let year = &month[0][..4];
            if layout.years.last().is_none_or(|(last, _)| last.as_ref() != year) {
                layout.years.push((year.to_string().into(), layout.rows.len()));
            }
            layout.rows.push(Row::Month {
                label: format!("{} {year}", month_name(month[0])).into(),
                photos: start..end,
            });
            layout.rows.extend((start..end).step_by(columns).map(|i| Row::Photos(i..end.min(i + columns))));
            start = end;
        }

        let mut sizes = Vec::with_capacity(layout.rows.len());
        for row in &layout.rows {
            let height = match row {
                Row::Month { .. } => MONTH_HEIGHT,
                Row::Photos(_) => tile + GAP,
            };
            layout.tops.push(layout.height);
            layout.height += height;
            sizes.push(size(px(0.), height));
        }
        layout.sizes = Rc::new(sizes);
        layout
    }

    pub fn row_at(&self, y: Pixels) -> usize {
        self.tops.partition_point(|top| *top <= y).saturating_sub(1)
    }

    /// The first photo that is not cut off at the top when scrolled to `y`.
    pub fn first_below(&self, y: Pixels) -> Option<usize> {
        self.rows.get(self.tops.partition_point(|top| *top < y)).map(|row| row.photos().start)
    }

    /// The photo at a point, and whether the point is on its left half, where newer photos are.
    /// A month heading stands for the front of that month.
    pub fn spot(&self, x: Pixels, y: Pixels) -> Option<(usize, bool)> {
        match self.rows.get(self.row_at(y))? {
            Row::Month { photos, .. } => Some((photos.start, true)),
            Row::Photos(photos) => {
                let columns = (x / (self.tile + GAP)).max(0.);
                let position = photos.start + columns as usize;
                if position >= photos.end { Some((photos.end - 1, false)) } else { Some((position, columns.fract() < 0.5)) }
            }
        }
    }

    /// The row that shows a photo, or its month heading when the photo comes right below it.
    pub fn row_of(&self, position: usize) -> usize {
        let row = self.rows.partition_point(|row| row.photos().start <= position);
        let row = row.saturating_sub(1);
        match row.checked_sub(1).map(|before| &self.rows[before]) {
            Some(Row::Month { .. }) => row - 1,
            _ => row,
        }
    }

    pub fn month_of(&self, row: usize) -> SharedString {
        self.rows[..=row]
            .iter()
            .rev()
            .find_map(|row| match row {
                Row::Month { label, .. } => Some(label.clone()),
                Row::Photos(_) => None,
            })
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::{GAP, Layout, MONTH_HEIGHT, Row, date_text, range_text};
    use gpui_kit::px;

    #[test]
    fn lays_out_months_rows_and_years() {
        let days = ["2024-05-03", "2024-05-02", "2024-05-01", "2007-12-31"];
        let layout = Layout::new(days.into_iter(), px(204.), px(110.));
        let month = |label: &'static str, photos| Row::Month { label: label.into(), photos };
        assert_eq!(
            layout.rows,
            [
                month("May 2024", 0..3),
                Row::Photos(0..2),
                Row::Photos(2..3),
                month("December 2007", 3..4),
                Row::Photos(3..4),
            ]
        );
        assert_eq!(layout.tile, px(100.));
        assert_eq!(layout.years, [("2024".into(), 0), ("2007".into(), 3)]);
        assert_eq!(layout.height, (MONTH_HEIGHT + px(0.)) * 2. + (px(100.) + GAP) * 3.);

        assert_eq!([0, 1, 2, 3].map(|photo| layout.row_of(photo)), [0, 0, 2, 3]);
        assert_eq!(layout.row_at(px(0.)), 0);
        assert_eq!(layout.row_at(MONTH_HEIGHT + px(1.)), 1);
        assert_eq!(layout.first_below(px(0.)), Some(0));
        assert_eq!(layout.first_below(MONTH_HEIGHT + px(1.)), Some(2));
        assert_eq!(layout.first_below(px(9999.)), None);
        assert_eq!(layout.spot(px(10.), px(5.)), Some((0, true)));
        assert_eq!(layout.spot(px(90.), MONTH_HEIGHT + px(5.)), Some((0, false)));
        assert_eq!(layout.spot(px(110.), MONTH_HEIGHT + px(5.)), Some((1, true)));
        assert_eq!(layout.spot(px(150.), MONTH_HEIGHT + px(120.)), Some((2, false)));
        assert_eq!(layout.month_of(2), "May 2024");
        assert_eq!(layout.month_of(4), "December 2007");
    }

    #[test]
    fn handles_no_photos() {
        let layout = Layout::new([].into_iter(), px(10.), px(110.));
        assert!(layout.rows.is_empty());
        assert_eq!(layout.row_at(px(5.)), 0);
        assert_eq!(layout.spot(px(5.), px(5.)), None);
    }

    #[test]
    fn writes_dates_in_words() {
        assert_eq!(date_text("2007-06-01"), "1 June 2007");
        assert_eq!(date_text("2026-12-28"), "28 December 2026");
        assert_eq!(range_text("2007-06-01", "2007-06-01"), "1 June 2007");
        assert_eq!(range_text("2007-06-01", "2026-12-28"), "1 June 2007 to 28 December 2026");
    }
}
