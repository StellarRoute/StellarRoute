import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";

import { MarketDepthChart } from "./MarketDepthChart";

const bids = [
  { price: 1.2, amount: 100, total: 0 },
  { price: 1.19, amount: 200, total: 0 },
];
const asks = [
  { price: 1.21, amount: 150, total: 0 },
  { price: 1.22, amount: 50, total: 0 },
];

describe("MarketDepthChart", () => {
  afterEach(cleanup);

  it("exposes an accessible name on the depth chart svg", () => {
    render(<MarketDepthChart bids={bids} asks={asks} />);

    const chart = screen.getByRole("img", { name: /market depth chart/i });
    expect(chart).toBeInTheDocument();
    expect(chart).toHaveAttribute("aria-label", expect.stringContaining("300"));
    expect(chart).toHaveAttribute("aria-label", expect.stringContaining("200"));
  });

  it("describes bid and ask depth via title elements on each fill area", () => {
    const { container } = render(<MarketDepthChart bids={bids} asks={asks} />);

    const titles = Array.from(container.querySelectorAll("polygon > title")).map(
      (el) => el.textContent,
    );
    expect(titles.some((t) => /bid depth/i.test(t ?? ""))).toBe(true);
    expect(titles.some((t) => /ask depth/i.test(t ?? ""))).toBe(true);
  });

  it("filters out nonfinite price or amount values and still renders without crashing", () => {
    const malformedBids = [
      { price: NaN, amount: 100, total: 0 },
      { price: 1.2, amount: Infinity, total: 0 },
      { price: 1.19, amount: 200, total: 0 },
    ];
    const malformedAsks = [
      { price: Infinity, amount: 150, total: 0 },
      { price: 1.21, amount: NaN, total: 0 },
      { price: 1.22, amount: 50, total: 0 },
    ];
    render(<MarketDepthChart bids={malformedBids} asks={malformedAsks} />);
    const chart = screen.getByRole("img", { name: /market depth chart/i });
    expect(chart).toBeInTheDocument();
    // Only the one valid bid (1.19/200) and one valid ask (1.22/50) survive
    const ariaLabel = chart.getAttribute("aria-label") ?? "";
    expect(ariaLabel).not.toContain("Infinity");
    expect(ariaLabel).not.toContain("NaN");
  });

  it("renders an empty chart without crashing when all points are malformed", () => {
    const badBids = [{ price: NaN, amount: NaN, total: 0 }];
    const badAsks = [{ price: Infinity, amount: -1, total: 0 }];
    expect(() =>
      render(<MarketDepthChart bids={badBids} asks={badAsks} />),
    ).not.toThrow();
  });

  it("polygon points contain no NaN or Infinity when given valid data", () => {
    const { container } = render(<MarketDepthChart bids={bids} asks={asks} />);
    const polygons = container.querySelectorAll("polygon");
    polygons.forEach((poly) => {
      const pts = poly.getAttribute("points") ?? "";
      expect(pts).not.toMatch(/NaN|Infinity/);
    });
  });
});
