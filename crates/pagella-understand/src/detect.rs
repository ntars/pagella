//! Lightweight ink connected-component detection and line grouping helpers for
//! OCR layout fixtures.

use std::collections::VecDeque;

use pagella_ir::Rect;

use crate::preprocess::GrayImage;

/// Finds 4-connected ink components (`pixel <= threshold`) and returns their
/// bounding boxes sorted top-to-bottom, left-to-right.
#[must_use]
pub fn connected_components(image: &GrayImage, threshold: u8) -> Vec<Rect> {
    let width = image.width;
    let height = image.height;
    let mut visited = vec![false; image.pixels.len()];
    let mut components = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let index = y * width + x;
            if visited[index] || image.pixels[index] > threshold {
                continue;
            }
            visited[index] = true;
            let mut queue = VecDeque::new();
            queue.push_back((x, y));
            let mut min_x = x;
            let mut min_y = y;
            let mut max_x = x;
            let mut max_y = y;
            while let Some((cx, cy)) = queue.pop_front() {
                min_x = min_x.min(cx);
                min_y = min_y.min(cy);
                max_x = max_x.max(cx);
                max_y = max_y.max(cy);
                let neighbors = [
                    (cx.wrapping_sub(1), cy),
                    (cx + 1, cy),
                    (cx, cy.wrapping_sub(1)),
                    (cx, cy + 1),
                ];
                for (nx, ny) in neighbors {
                    if nx >= width || ny >= height {
                        continue;
                    }
                    let neighbor = ny * width + nx;
                    if !visited[neighbor] && image.pixels[neighbor] <= threshold {
                        visited[neighbor] = true;
                        queue.push_back((nx, ny));
                    }
                }
            }
            components.push(Rect::new(
                min_x as f64,
                min_y as f64,
                (max_x - min_x + 1) as f64,
                (max_y - min_y + 1) as f64,
            ));
        }
    }
    components.sort_by(|left, right| {
        left.y
            .total_cmp(&right.y)
            .then(left.x.total_cmp(&right.x))
            .then(left.width.total_cmp(&right.width))
    });
    components
}

fn vertical_center(rect: &Rect) -> f64 {
    rect.y + rect.height.max(0.0) / 2.0
}

/// Groups component boxes into horizontal text lines by vertical overlap.
///
/// Components whose vertical centers are within `y_tolerance` join the same
/// line; invalid/non-positive tolerance falls back to `2.0`. Line boxes are
/// sorted top-to-bottom, left-to-right.
#[must_use]
pub fn group_components_into_lines(components: &[Rect], y_tolerance: f64) -> Vec<Rect> {
    let tolerance = if y_tolerance.is_finite() && y_tolerance > 0.0 {
        y_tolerance
    } else {
        2.0
    };
    if components.is_empty() {
        return Vec::new();
    }
    let mut sorted: Vec<&Rect> = components.iter().collect();
    sorted.sort_by(|left, right| {
        vertical_center(left)
            .total_cmp(&vertical_center(right))
            .then(left.x.total_cmp(&right.x))
    });
    let mut lines: Vec<Rect> = Vec::new();
    let mut current: Vec<&Rect> = Vec::new();
    let mut current_center = vertical_center(sorted[0]);
    for component in sorted {
        let center = vertical_center(component);
        if current.is_empty() || (center - current_center).abs() <= tolerance {
            if current.is_empty() {
                current_center = center;
            } else {
                let count = current.len() as f64;
                current_center = (current_center * (count - 1.0) + center) / count;
            }
            current.push(component);
        } else {
            lines.push(merge_line(&current));
            current.clear();
            current_center = center;
            current.push(component);
        }
    }
    if !current.is_empty() {
        lines.push(merge_line(&current));
    }
    lines.sort_by(|left, right| left.y.total_cmp(&right.y).then(left.x.total_cmp(&right.x)));
    lines
}

fn merge_line(components: &[&Rect]) -> Rect {
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for rect in components {
        min_x = min_x.min(rect.x);
        min_y = min_y.min(rect.y);
        max_x = max_x.max(rect.x + rect.width.max(0.0));
        max_y = max_y.max(rect.y + rect.height.max(0.0));
    }
    Rect::new(min_x, min_y, max_x - min_x, max_y - min_y)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draw_rect(image: &mut GrayImage, x: usize, y: usize, width: usize, height: usize) {
        for row in y..y + height {
            for column in x..x + width {
                image.pixels[row * image.width + column] = 0;
            }
        }
    }

    #[test]
    fn detects_connected_components_and_line_groups() {
        let mut pixels = vec![255u8; 32 * 32];
        let mut image = GrayImage::new(32, 32, pixels.clone()).expect("image");
        draw_rect(&mut image, 4, 4, 8, 4);
        draw_rect(&mut image, 14, 4, 10, 4);
        draw_rect(&mut image, 4, 16, 6, 4);
        pixels[0] = 128;
        let components = connected_components(&image, 80);
        assert_eq!(components.len(), 3);
        let lines = group_components_into_lines(&components, 2.0);
        assert_eq!(lines.len(), 2);
        assert_eq!(
            (lines[0].x, lines[0].y, lines[0].width, lines[0].height),
            (4.0, 4.0, 20.0, 4.0)
        );
        assert_eq!(
            (lines[1].x, lines[1].y, lines[1].width, lines[1].height),
            (4.0, 16.0, 6.0, 4.0)
        );
        let blank = GrayImage::new(8, 8, vec![255; 64]).expect("blank");
        assert!(connected_components(&blank, 80).is_empty());
        assert!(group_components_into_lines(&[], 2.0).is_empty());
    }

    #[test]
    fn falls_back_on_invalid_tolerance_and_sorts_lines() {
        let components = vec![
            Rect::new(0.0, 20.0, 10.0, 4.0),
            Rect::new(30.0, 0.0, 5.0, 4.0),
            Rect::new(0.0, 0.0, 5.0, 4.0),
        ];
        let lines = group_components_into_lines(&components, f64::NAN);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].x, 0.0);
        assert_eq!(lines[0].width, 35.0);
        assert_eq!(lines[1].y, 20.0);
    }
}
