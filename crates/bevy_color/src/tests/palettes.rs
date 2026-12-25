//! Compares the palettes with the colors that W3C and Tailwind publish.

use crate::{
    palettes::{basic, css, tailwind::*},
    ColorToPacked, Oklcha, Srgba,
};

/// The bytes of an opaque color.
fn bytes(rgb: u32) -> [u8; 4] {
    let [_, red, green, blue] = rgb.to_be_bytes();
    [red, green, blue, 255]
}

/// The values are from the table in <https://www.w3.org/TR/css-color-4/#named-colors>.
#[test]
fn css_colors_match_the_specification() {
    let published = [
        (basic::AQUA, 0x00ffff),
        (basic::BLACK, 0x000000),
        (basic::BLUE, 0x0000ff),
        (basic::FUCHSIA, 0xff00ff),
        (basic::GRAY, 0x808080),
        (basic::GREEN, 0x008000),
        (basic::LIME, 0x00ff00),
        (basic::MAROON, 0x800000),
        (basic::NAVY, 0x000080),
        (basic::OLIVE, 0x808000),
        (basic::PURPLE, 0x800080),
        (basic::RED, 0xff0000),
        (basic::SILVER, 0xc0c0c0),
        (basic::TEAL, 0x008080),
        (basic::WHITE, 0xffffff),
        (basic::YELLOW, 0xffff00),
        (css::ALICE_BLUE, 0xf0f8ff),
        (css::ANTIQUE_WHITE, 0xfaebd7),
        (css::AQUA, 0x00ffff),
        (css::AQUAMARINE, 0x7fffd4),
        (css::AZURE, 0xf0ffff),
        (css::BEIGE, 0xf5f5dc),
        (css::BISQUE, 0xffe4c4),
        (css::BLANCHED_ALMOND, 0xffebcd),
        (css::BLUE_VIOLET, 0x8a2be2),
        (css::BROWN, 0xa52a2a),
        (css::BURLYWOOD, 0xdeb887),
        (css::CADET_BLUE, 0x5f9ea0),
        (css::CHARTREUSE, 0x7fff00),
        (css::CHOCOLATE, 0xd2691e),
        (css::CORAL, 0xff7f50),
        (css::CORNFLOWER_BLUE, 0x6495ed),
        (css::CORNSILK, 0xfff8dc),
        (css::CRIMSON, 0xdc143c),
        (css::DARK_BLUE, 0x00008b),
        (css::DARK_CYAN, 0x008b8b),
        (css::DARK_GOLDENROD, 0xb8860b),
        (css::DARK_GRAY, 0xa9a9a9),
        (css::DARK_GREEN, 0x006400),
        (css::DARK_GREY, 0xa9a9a9),
        (css::DARK_KHAKI, 0xbdb76b),
        (css::DARK_MAGENTA, 0x8b008b),
        (css::DARK_OLIVEGREEN, 0x556b2f),
        (css::DARK_ORANGE, 0xff8c00),
        (css::DARK_ORCHID, 0x9932cc),
        (css::DARK_RED, 0x8b0000),
        (css::DARK_SALMON, 0xe9967a),
        (css::DARK_SEA_GREEN, 0x8fbc8f),
        (css::DARK_SLATE_BLUE, 0x483d8b),
        (css::DARK_SLATE_GRAY, 0x2f4f4f),
        (css::DARK_SLATE_GREY, 0x2f4f4f),
        (css::DARK_TURQUOISE, 0x00ced1),
        (css::DARK_VIOLET, 0x9400d3),
        (css::DEEP_PINK, 0xff1493),
        (css::DEEP_SKY_BLUE, 0x00bfff),
        (css::DIM_GRAY, 0x696969),
        (css::DIM_GREY, 0x696969),
        (css::DODGER_BLUE, 0x1e90ff),
        (css::FIRE_BRICK, 0xb22222),
        (css::FLORAL_WHITE, 0xfffaf0),
        (css::FOREST_GREEN, 0x228b22),
        (css::GAINSBORO, 0xdcdcdc),
        (css::GHOST_WHITE, 0xf8f8ff),
        (css::GOLD, 0xffd700),
        (css::GOLDENROD, 0xdaa520),
        (css::GREEN_YELLOW, 0xadff2f),
        (css::GREY, 0x808080),
        (css::HONEYDEW, 0xf0fff0),
        (css::HOT_PINK, 0xff69b4),
        (css::INDIAN_RED, 0xcd5c5c),
        (css::INDIGO, 0x4b0082),
        (css::IVORY, 0xfffff0),
        (css::KHAKI, 0xf0e68c),
        (css::LAVENDER, 0xe6e6fa),
        (css::LAVENDER_BLUSH, 0xfff0f5),
        (css::LAWN_GREEN, 0x7cfc00),
        (css::LEMON_CHIFFON, 0xfffacd),
        (css::LIGHT_BLUE, 0xadd8e6),
        (css::LIGHT_CORAL, 0xf08080),
        (css::LIGHT_CYAN, 0xe0ffff),
        (css::LIGHT_GOLDENROD_YELLOW, 0xfafad2),
        (css::LIGHT_GRAY, 0xd3d3d3),
        (css::LIGHT_GREEN, 0x90ee90),
        (css::LIGHT_GREY, 0xd3d3d3),
        (css::LIGHT_PINK, 0xffb6c1),
        (css::LIGHT_SALMON, 0xffa07a),
        (css::LIGHT_SEA_GREEN, 0x20b2aa),
        (css::LIGHT_SKY_BLUE, 0x87cefa),
        (css::LIGHT_SLATE_GRAY, 0x778899),
        (css::LIGHT_SLATE_GREY, 0x778899),
        (css::LIGHT_STEEL_BLUE, 0xb0c4de),
        (css::LIGHT_YELLOW, 0xffffe0),
        (css::LIMEGREEN, 0x32cd32),
        (css::LINEN, 0xfaf0e6),
        (css::MAGENTA, 0xff00ff),
        (css::MEDIUM_AQUAMARINE, 0x66cdaa),
        (css::MEDIUM_BLUE, 0x0000cd),
        (css::MEDIUM_ORCHID, 0xba55d3),
        (css::MEDIUM_PURPLE, 0x9370db),
        (css::MEDIUM_SEA_GREEN, 0x3cb371),
        (css::MEDIUM_SLATE_BLUE, 0x7b68ee),
        (css::MEDIUM_SPRING_GREEN, 0x00fa9a),
        (css::MEDIUM_TURQUOISE, 0x48d1cc),
        (css::MEDIUM_VIOLET_RED, 0xc71585),
        (css::MIDNIGHT_BLUE, 0x191970),
        (css::MINT_CREAM, 0xf5fffa),
        (css::MISTY_ROSE, 0xffe4e1),
        (css::MOCCASIN, 0xffe4b5),
        (css::NAVAJO_WHITE, 0xffdead),
        (css::OLD_LACE, 0xfdf5e6),
        (css::OLIVE_DRAB, 0x6b8e23),
        (css::ORANGE, 0xffa500),
        (css::ORANGE_RED, 0xff4500),
        (css::ORCHID, 0xda70d6),
        (css::PALE_GOLDENROD, 0xeee8aa),
        (css::PALE_GREEN, 0x98fb98),
        (css::PALE_TURQUOISE, 0xafeeee),
        (css::PALE_VIOLETRED, 0xdb7093),
        (css::PAPAYA_WHIP, 0xffefd5),
        (css::PEACHPUFF, 0xffdab9),
        (css::PERU, 0xcd853f),
        (css::PINK, 0xffc0cb),
        (css::PLUM, 0xdda0dd),
        (css::POWDER_BLUE, 0xb0e0e6),
        (css::REBECCA_PURPLE, 0x663399),
        (css::ROSY_BROWN, 0xbc8f8f),
        (css::ROYAL_BLUE, 0x4169e1),
        (css::SADDLE_BROWN, 0x8b4513),
        (css::SALMON, 0xfa8072),
        (css::SANDY_BROWN, 0xf4a460),
        (css::SEA_GREEN, 0x2e8b57),
        (css::SEASHELL, 0xfff5ee),
        (css::SIENNA, 0xa0522d),
        (css::SKY_BLUE, 0x87ceeb),
        (css::SLATE_BLUE, 0x6a5acd),
        (css::SLATE_GRAY, 0x708090),
        (css::SLATE_GREY, 0x708090),
        (css::SNOW, 0xfffafa),
        (css::SPRING_GREEN, 0x00ff7f),
        (css::STEEL_BLUE, 0x4682b4),
        (css::TAN, 0xd2b48c),
        (css::THISTLE, 0xd8bfd8),
        (css::TOMATO, 0xff6347),
        (css::TURQUOISE, 0x40e0d0),
        (css::VIOLET, 0xee82ee),
        (css::WHEAT, 0xf5deb3),
        (css::WHITE_SMOKE, 0xf5f5f5),
        (css::YELLOW_GREEN, 0x9acd32),
    ];
    for (color, rgb) in published {
        assert_eq!(color.to_u8_array(), bytes(rgb), "#{rgb:06x}");
    }
}

/// Tailwind publishes these families as hexadecimal numbers in version 3.4.17:
/// <https://github.com/tailwindlabs/tailwindcss/blob/v3.4.17/src/public/colors.js>.
#[test]
fn tailwind_colors_match_version_3() {
    let published = [
        (
            [
                AMBER_50, AMBER_100, AMBER_200, AMBER_300, AMBER_400, AMBER_500, AMBER_600,
                AMBER_700, AMBER_800, AMBER_900, AMBER_950,
            ],
            [
                0xfffbeb, 0xfef3c7, 0xfde68a, 0xfcd34d, 0xfbbf24, 0xf59e0b, 0xd97706, 0xb45309,
                0x92400e, 0x78350f, 0x451a03,
            ],
        ),
        (
            [
                BLUE_50, BLUE_100, BLUE_200, BLUE_300, BLUE_400, BLUE_500, BLUE_600, BLUE_700,
                BLUE_800, BLUE_900, BLUE_950,
            ],
            [
                0xeff6ff, 0xdbeafe, 0xbfdbfe, 0x93c5fd, 0x60a5fa, 0x3b82f6, 0x2563eb, 0x1d4ed8,
                0x1e40af, 0x1e3a8a, 0x172554,
            ],
        ),
        (
            [
                CYAN_50, CYAN_100, CYAN_200, CYAN_300, CYAN_400, CYAN_500, CYAN_600, CYAN_700,
                CYAN_800, CYAN_900, CYAN_950,
            ],
            [
                0xecfeff, 0xcffafe, 0xa5f3fc, 0x67e8f9, 0x22d3ee, 0x06b6d4, 0x0891b2, 0x0e7490,
                0x155e75, 0x164e63, 0x083344,
            ],
        ),
        (
            [
                EMERALD_50,
                EMERALD_100,
                EMERALD_200,
                EMERALD_300,
                EMERALD_400,
                EMERALD_500,
                EMERALD_600,
                EMERALD_700,
                EMERALD_800,
                EMERALD_900,
                EMERALD_950,
            ],
            [
                0xecfdf5, 0xd1fae5, 0xa7f3d0, 0x6ee7b7, 0x34d399, 0x10b981, 0x059669, 0x047857,
                0x065f46, 0x064e3b, 0x022c22,
            ],
        ),
        (
            [
                FUCHSIA_50,
                FUCHSIA_100,
                FUCHSIA_200,
                FUCHSIA_300,
                FUCHSIA_400,
                FUCHSIA_500,
                FUCHSIA_600,
                FUCHSIA_700,
                FUCHSIA_800,
                FUCHSIA_900,
                FUCHSIA_950,
            ],
            [
                0xfdf4ff, 0xfae8ff, 0xf5d0fe, 0xf0abfc, 0xe879f9, 0xd946ef, 0xc026d3, 0xa21caf,
                0x86198f, 0x701a75, 0x4a044e,
            ],
        ),
        (
            [
                GRAY_50, GRAY_100, GRAY_200, GRAY_300, GRAY_400, GRAY_500, GRAY_600, GRAY_700,
                GRAY_800, GRAY_900, GRAY_950,
            ],
            [
                0xf9fafb, 0xf3f4f6, 0xe5e7eb, 0xd1d5db, 0x9ca3af, 0x6b7280, 0x4b5563, 0x374151,
                0x1f2937, 0x111827, 0x030712,
            ],
        ),
        (
            [
                GREEN_50, GREEN_100, GREEN_200, GREEN_300, GREEN_400, GREEN_500, GREEN_600,
                GREEN_700, GREEN_800, GREEN_900, GREEN_950,
            ],
            [
                0xf0fdf4, 0xdcfce7, 0xbbf7d0, 0x86efac, 0x4ade80, 0x22c55e, 0x16a34a, 0x15803d,
                0x166534, 0x14532d, 0x052e16,
            ],
        ),
        (
            [
                INDIGO_50, INDIGO_100, INDIGO_200, INDIGO_300, INDIGO_400, INDIGO_500, INDIGO_600,
                INDIGO_700, INDIGO_800, INDIGO_900, INDIGO_950,
            ],
            [
                0xeef2ff, 0xe0e7ff, 0xc7d2fe, 0xa5b4fc, 0x818cf8, 0x6366f1, 0x4f46e5, 0x4338ca,
                0x3730a3, 0x312e81, 0x1e1b4b,
            ],
        ),
        (
            [
                LIME_50, LIME_100, LIME_200, LIME_300, LIME_400, LIME_500, LIME_600, LIME_700,
                LIME_800, LIME_900, LIME_950,
            ],
            [
                0xf7fee7, 0xecfccb, 0xd9f99d, 0xbef264, 0xa3e635, 0x84cc16, 0x65a30d, 0x4d7c0f,
                0x3f6212, 0x365314, 0x1a2e05,
            ],
        ),
        (
            [
                NEUTRAL_50,
                NEUTRAL_100,
                NEUTRAL_200,
                NEUTRAL_300,
                NEUTRAL_400,
                NEUTRAL_500,
                NEUTRAL_600,
                NEUTRAL_700,
                NEUTRAL_800,
                NEUTRAL_900,
                NEUTRAL_950,
            ],
            [
                0xfafafa, 0xf5f5f5, 0xe5e5e5, 0xd4d4d4, 0xa3a3a3, 0x737373, 0x525252, 0x404040,
                0x262626, 0x171717, 0x0a0a0a,
            ],
        ),
        (
            [
                ORANGE_50, ORANGE_100, ORANGE_200, ORANGE_300, ORANGE_400, ORANGE_500, ORANGE_600,
                ORANGE_700, ORANGE_800, ORANGE_900, ORANGE_950,
            ],
            [
                0xfff7ed, 0xffedd5, 0xfed7aa, 0xfdba74, 0xfb923c, 0xf97316, 0xea580c, 0xc2410c,
                0x9a3412, 0x7c2d12, 0x431407,
            ],
        ),
        (
            [
                PINK_50, PINK_100, PINK_200, PINK_300, PINK_400, PINK_500, PINK_600, PINK_700,
                PINK_800, PINK_900, PINK_950,
            ],
            [
                0xfdf2f8, 0xfce7f3, 0xfbcfe8, 0xf9a8d4, 0xf472b6, 0xec4899, 0xdb2777, 0xbe185d,
                0x9d174d, 0x831843, 0x500724,
            ],
        ),
        (
            [
                PURPLE_50, PURPLE_100, PURPLE_200, PURPLE_300, PURPLE_400, PURPLE_500, PURPLE_600,
                PURPLE_700, PURPLE_800, PURPLE_900, PURPLE_950,
            ],
            [
                0xfaf5ff, 0xf3e8ff, 0xe9d5ff, 0xd8b4fe, 0xc084fc, 0xa855f7, 0x9333ea, 0x7e22ce,
                0x6b21a8, 0x581c87, 0x3b0764,
            ],
        ),
        (
            [
                RED_50, RED_100, RED_200, RED_300, RED_400, RED_500, RED_600, RED_700, RED_800,
                RED_900, RED_950,
            ],
            [
                0xfef2f2, 0xfee2e2, 0xfecaca, 0xfca5a5, 0xf87171, 0xef4444, 0xdc2626, 0xb91c1c,
                0x991b1b, 0x7f1d1d, 0x450a0a,
            ],
        ),
        (
            [
                ROSE_50, ROSE_100, ROSE_200, ROSE_300, ROSE_400, ROSE_500, ROSE_600, ROSE_700,
                ROSE_800, ROSE_900, ROSE_950,
            ],
            [
                0xfff1f2, 0xffe4e6, 0xfecdd3, 0xfda4af, 0xfb7185, 0xf43f5e, 0xe11d48, 0xbe123c,
                0x9f1239, 0x881337, 0x4c0519,
            ],
        ),
        (
            [
                SKY_50, SKY_100, SKY_200, SKY_300, SKY_400, SKY_500, SKY_600, SKY_700, SKY_800,
                SKY_900, SKY_950,
            ],
            [
                0xf0f9ff, 0xe0f2fe, 0xbae6fd, 0x7dd3fc, 0x38bdf8, 0x0ea5e9, 0x0284c7, 0x0369a1,
                0x075985, 0x0c4a6e, 0x082f49,
            ],
        ),
        (
            [
                SLATE_50, SLATE_100, SLATE_200, SLATE_300, SLATE_400, SLATE_500, SLATE_600,
                SLATE_700, SLATE_800, SLATE_900, SLATE_950,
            ],
            [
                0xf8fafc, 0xf1f5f9, 0xe2e8f0, 0xcbd5e1, 0x94a3b8, 0x64748b, 0x475569, 0x334155,
                0x1e293b, 0x0f172a, 0x020617,
            ],
        ),
        (
            [
                STONE_50, STONE_100, STONE_200, STONE_300, STONE_400, STONE_500, STONE_600,
                STONE_700, STONE_800, STONE_900, STONE_950,
            ],
            [
                0xfafaf9, 0xf5f5f4, 0xe7e5e4, 0xd6d3d1, 0xa8a29e, 0x78716c, 0x57534e, 0x44403c,
                0x292524, 0x1c1917, 0x0c0a09,
            ],
        ),
        (
            [
                TEAL_50, TEAL_100, TEAL_200, TEAL_300, TEAL_400, TEAL_500, TEAL_600, TEAL_700,
                TEAL_800, TEAL_900, TEAL_950,
            ],
            [
                0xf0fdfa, 0xccfbf1, 0x99f6e4, 0x5eead4, 0x2dd4bf, 0x14b8a6, 0x0d9488, 0x0f766e,
                0x115e59, 0x134e4a, 0x042f2e,
            ],
        ),
        (
            [
                VIOLET_50, VIOLET_100, VIOLET_200, VIOLET_300, VIOLET_400, VIOLET_500, VIOLET_600,
                VIOLET_700, VIOLET_800, VIOLET_900, VIOLET_950,
            ],
            [
                0xf5f3ff, 0xede9fe, 0xddd6fe, 0xc4b5fd, 0xa78bfa, 0x8b5cf6, 0x7c3aed, 0x6d28d9,
                0x5b21b6, 0x4c1d95, 0x2e1065,
            ],
        ),
        (
            [
                YELLOW_50, YELLOW_100, YELLOW_200, YELLOW_300, YELLOW_400, YELLOW_500, YELLOW_600,
                YELLOW_700, YELLOW_800, YELLOW_900, YELLOW_950,
            ],
            [
                0xfefce8, 0xfef9c3, 0xfef08a, 0xfde047, 0xfacc15, 0xeab308, 0xca8a04, 0xa16207,
                0x854d0e, 0x713f12, 0x422006,
            ],
        ),
        (
            [
                ZINC_50, ZINC_100, ZINC_200, ZINC_300, ZINC_400, ZINC_500, ZINC_600, ZINC_700,
                ZINC_800, ZINC_900, ZINC_950,
            ],
            [
                0xfafafa, 0xf4f4f5, 0xe4e4e7, 0xd4d4d8, 0xa1a1aa, 0x71717a, 0x52525b, 0x3f3f46,
                0x27272a, 0x18181b, 0x09090b,
            ],
        ),
    ];
    for (colors, rgbs) in published {
        assert_eq!(colors.map(Srgba::to_u8_array), rgbs.map(bytes));
    }
}

/// Families that are new in version 4, which publishes only Oklch, rounded to three digits:
/// <https://github.com/tailwindlabs/tailwindcss/blob/v4.3.0/packages/tailwindcss/theme.css>.
#[test]
fn tailwind_colors_match_version_4() {
    let published = [
        (MAUVE_50, [0.985, 0.0, 0.0]),
        (MAUVE_100, [0.96, 0.003, 325.6]),
        (MAUVE_200, [0.922, 0.005, 325.62]),
        (MAUVE_300, [0.865, 0.012, 325.68]),
        (MAUVE_400, [0.711, 0.019, 323.02]),
        (MAUVE_500, [0.542, 0.034, 322.5]),
        (MAUVE_600, [0.435, 0.029, 321.78]),
        (MAUVE_700, [0.364, 0.029, 323.89]),
        (MAUVE_800, [0.263, 0.024, 320.12]),
        (MAUVE_900, [0.212, 0.019, 322.12]),
        (MAUVE_950, [0.145, 0.008, 326.0]),
        (MIST_50, [0.987, 0.002, 197.1]),
        (MIST_100, [0.963, 0.002, 197.1]),
        (MIST_200, [0.925, 0.005, 214.3]),
        (MIST_300, [0.872, 0.007, 219.6]),
        (MIST_400, [0.723, 0.014, 214.4]),
        (MIST_500, [0.56, 0.021, 213.5]),
        (MIST_600, [0.45, 0.017, 213.2]),
        (MIST_700, [0.378, 0.015, 216.0]),
        (MIST_800, [0.275, 0.011, 216.9]),
        (MIST_900, [0.218, 0.008, 223.9]),
        (MIST_950, [0.148, 0.004, 228.8]),
        (OLIVE_50, [0.988, 0.003, 106.5]),
        (OLIVE_100, [0.966, 0.005, 106.5]),
        (OLIVE_200, [0.93, 0.007, 106.5]),
        (OLIVE_300, [0.88, 0.011, 106.6]),
        (OLIVE_400, [0.737, 0.021, 106.9]),
        (OLIVE_500, [0.58, 0.031, 107.3]),
        (OLIVE_600, [0.466, 0.025, 107.3]),
        (OLIVE_700, [0.394, 0.023, 107.4]),
        (OLIVE_800, [0.286, 0.016, 107.4]),
        (OLIVE_900, [0.228, 0.013, 107.4]),
        (OLIVE_950, [0.153, 0.006, 107.1]),
        (TAUPE_50, [0.986, 0.002, 67.8]),
        (TAUPE_100, [0.96, 0.002, 17.2]),
        (TAUPE_200, [0.922, 0.005, 34.3]),
        (TAUPE_300, [0.868, 0.007, 39.5]),
        (TAUPE_400, [0.714, 0.014, 41.2]),
        (TAUPE_500, [0.547, 0.021, 43.1]),
        (TAUPE_600, [0.438, 0.017, 39.3]),
        (TAUPE_700, [0.367, 0.016, 35.7]),
        (TAUPE_800, [0.268, 0.011, 36.5]),
        (TAUPE_900, [0.214, 0.009, 43.1]),
        (TAUPE_950, [0.147, 0.004, 49.3]),
    ];
    for (color, [lightness, chroma, hue]) in published {
        let expected = Srgba::from(Oklcha::lch(lightness, chroma, hue)).to_u8_array();
        let actual = color.to_u8_array();
        for (actual, expected) in actual.into_iter().zip(expected) {
            assert!(
                actual.abs_diff(expected) <= 1,
                "{color:?} is not oklch({lightness} {chroma} {hue})"
            );
        }
    }
}
