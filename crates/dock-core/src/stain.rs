//! Glass of a colour through and through, and the colour a picture lends it.

/// Red, green and blue of the glass, and how much of what it shows takes them, from 0 to 1.
pub type Stain = [f32; 4];

/// The letters on the glass are white, so it gets no lighter than this.
const LIGHTEST: f32 = 0.42;
/// Even the strongest colour leaves something of what lies behind.
const STRONGEST: f32 = 0.95;
/// Hues are told apart this finely.
const HUES: usize = 24;
/// A picture with less colour than this in all is a grey one.
const GREY: f32 = 0.035;

pub fn light([r, g, b]: [f32; 3]) -> f32 {
    r * 0.2126 + g * 0.7152 + b * 0.0722
}

pub fn stain(colour: [f32; 3], strong: f32) -> Stain {
    let by = (LIGHTEST / light(colour).max(1e-3)).min(1.0);
    let [r, g, b] = colour.map(|part| part.clamp(0.0, 1.0) * by);
    [r, g, b, strong.clamp(0.0, 1.0) * STRONGEST]
}

/// The colour somebody would call a picture by: of all hues the one that takes up most of it,
/// where lively and light places count for more. A grey one gives a grey.
pub fn dominant(pixels: impl Iterator<Item = [f32; 3]>) -> [f32; 3] {
    // Red, green, blue and weight for each hue, and of everything.
    let (mut hues, mut all, mut count) = ([[0.0f32; 4]; HUES], [0.0f32; 3], 0.0f32);
    for colour in pixels {
        let [r, g, b] = colour;
        let (most, least) = (r.max(g).max(b), r.min(g).min(b));
        let wide = most - least;
        (0..3).for_each(|i| all[i] += colour[i]);
        count += 1.0;
        if wide < 0.06 {
            continue;
        }
        let sixth = if most == r {
            ((g - b) / wide).rem_euclid(6.0)
        } else if most == g {
            (b - r) / wide + 2.0
        } else {
            (r - g) / wide + 4.0
        };
        // Neither almost black nor almost white says much of a colour.
        let weight = wide * wide / most * (0.35 + most);
        let hue = &mut hues[(sixth / 6.0 * HUES as f32) as usize % HUES];
        (0..3).for_each(|i| hue[i] += colour[i] * weight);
        hue[3] += weight;
    }
    let whole: f32 = hues.iter().map(|hue| hue[3]).sum();
    if whole / count.max(1.0) < GREY {
        return all.map(|part| part / count.max(1.0));
    }
    // One colour may lie on both sides of a border.
    let near = |n: usize, i: usize| hues[n][i] + 0.6 * (hues[(n + 1) % HUES][i] + hues[(n + HUES - 1) % HUES][i]);
    let best = (0..HUES).max_by(|a, b| near(*a, 3).total_cmp(&near(*b, 3))).unwrap_or(0);
    let mean: [f32; 3] = std::array::from_fn(|i| near(best, i) / near(best, 3));
    // As light as it gets: how dark the picture is says nothing of its colour.
    let most = mean.into_iter().fold(1e-3, f32::max);
    mean.map(|part| part / most * most.max(0.8))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: [f32; 3] = [0.7, 0.1, 0.1];
    const BLUE: [f32; 3] = [0.1, 0.2, 0.8];
    const BLACK: [f32; 3] = [0.03, 0.03, 0.03];

    fn of(parts: &[([f32; 3], usize)]) -> [f32; 3] {
        dominant(parts.iter().flat_map(|(colour, count)| std::iter::repeat_n(*colour, *count)))
    }

    #[test]
    fn a_picture_is_called_by_the_colour_most_of_it_has() {
        let [r, g, b] = of(&[(BLACK, 800), (RED, 60), (BLUE, 140)]);
        assert!(b > 0.75 && r < 0.3 && g < 0.4, "{r} {g} {b}");
        let [r, _, b] = of(&[(BLACK, 800), (RED, 140), (BLUE, 60)]);
        assert!(r > 0.75 && b < 0.3);
        // Reds on both sides of the border between them are one colour.
        let [r, ..] = of(&[([0.8, 0.0, 0.05], 70), ([0.8, 0.05, 0.0], 70), (BLUE, 100)]);
        assert!(r > 0.75);
    }

    #[test]
    fn a_grey_picture_and_none_at_all_stay_grey() {
        for parts in [&[(BLACK, 90), ([0.9, 0.9, 0.9], 90)][..], &[(BLACK, 2000), (RED, 2)], &[]] {
            let [r, g, b] = of(parts);
            assert!((r - g).abs() < 0.02 && (g - b).abs() < 0.02, "{r} {g} {b}");
        }
    }

    #[test]
    fn white_letters_can_be_read_on_any_of_them() {
        for colour in [[1.0, 1.0, 1.0], [1.0, 1.0, 0.0], [0.0, 1.0, 1.0], [1.0, 0.0, 0.0]] {
            let [r, g, b, a] = stain(colour, 1.0);
            assert!(light([r, g, b]) <= LIGHTEST + 1e-4 && a < 1.0);
        }
        // A dark one stays as it was mixed, and without strength there is none.
        assert_eq!(stain([0.2, 0.0, 0.1], 0.0), [0.2, 0.0, 0.1, 0.0]);
    }
}
