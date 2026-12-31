import { describe, expect, test } from "nsh/test";
import { LOOKS } from "./exact-text";
import theme from "./theme.json";

interface Color {
  channels: number[];
  alpha: number;
}

/** Reads `oklch(lightness chroma hue / alpha)`, as the theme writes colors, into sRGB. */
function color(text: string): Color {
  const [lightness = 0, chroma = 0, hue = 0, alpha = 1] = (text.match(/[\d.]+/g) ?? []).map(Number);
  const greenRed = chroma * Math.cos((hue * Math.PI) / 180);
  const blueYellow = chroma * Math.sin((hue * Math.PI) / 180);
  const long = (lightness + 0.3963377774 * greenRed + 0.2158037573 * blueYellow) ** 3;
  const medium = (lightness - 0.1055613458 * greenRed - 0.0638541728 * blueYellow) ** 3;
  const short = (lightness - 0.0894841775 * greenRed - 1.291485548 * blueYellow) ** 3;
  const linear = [
    4.0767416621 * long - 3.3077115913 * medium + 0.2309699292 * short,
    -1.2684380046 * long + 2.6097574011 * medium - 0.3413193965 * short,
    -0.0041960863 * long - 0.7034186147 * medium + 1.707614701 * short,
  ];
  return { channels: linear.map(encode), alpha };
}

function encode(value: number): number {
  const clamped = Math.min(Math.max(value, 0), 1);
  return clamped <= 0.0031308 ? 12.92 * clamped : 1.055 * clamped ** (1 / 2.4) - 0.055;
}

/** What shows of `top` over `bottom`, which is opaque. */
function over(top: Color, bottom: Color): Color {
  const mix = (channel: number, index: number) =>
    top.alpha * channel + (1 - top.alpha) * (bottom.channels[index] ?? 0);
  return { channels: top.channels.map(mix), alpha: 1 };
}

function luminance({ channels }: Color): number {
  const [red = 0, green = 0, blue = 0] = channels.map((value) =>
    value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4,
  );
  return 0.2126 * red + 0.7152 * green + 0.0722 * blue;
}

/** The contrast ratio of WCAG. */
function contrast(one: Color, other: Color): number {
  const [high = 0, low = 0] = [luminance(one), luminance(other)].sort(
    (first, second) => second - first,
  );
  return (high + 0.05) / (low + 0.05);
}

describe("the theme", () => {
  for (const mode of ["light", "dark"] as const) {
    const colors = theme.cssVars[mode];
    const page = color(colors.background);
    const on = (...layers: string[]) =>
      layers.reduce((under, layer) => over(color(layer), under), page);

    test(`${mode}: the edge of a field or an outline button is 3:1 against what is behind`, () => {
      const surfaces = [page, on(colors.popover)];
      // A field is filled with the page color also in a dialog, which has the popover color.
      for (const behind of surfaces) {
        for (const fill of surfaces) {
          expect(contrast(over(color(colors.input), fill), behind)).toBeGreaterThanOrEqual(3);
        }
      }
    });

    test(`${mode}: text is 4.5:1 in a choice and in an exact text, on a mark too`, () => {
      const box = on(colors.card, colors.muted);
      const alpha = Number(/bg-warning\/(\d+)/.exec(LOOKS.mark)?.[1]) / 100;
      const mark = over({ ...color(colors.warning), alpha }, box);
      for (const behind of [on(colors.card), box]) {
        expect(contrast(color(colors["muted-foreground"]), behind)).toBeGreaterThanOrEqual(4.5);
      }
      for (const behind of [on(colors.card), box, mark]) {
        expect(contrast(color(colors.foreground), behind)).toBeGreaterThanOrEqual(4.5);
      }
    });

    test(`${mode}: the colors of a state are 3:1, on a selected row too`, () => {
      const rows = [page, on(colors.accent), on(colors.sidebar), on(colors.sidebar, colors.accent)];
      // An exact text warns in a box of its own.
      rows.push(on(colors.card, colors.muted));
      const states = [colors.success, colors.warning, colors.info, colors["destructive-text"]];
      for (const behind of rows) {
        for (const state of states) {
          expect(contrast(color(state), behind)).toBeGreaterThanOrEqual(3);
        }
      }
    });
  }
});
