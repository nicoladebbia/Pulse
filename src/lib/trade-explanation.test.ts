import { describe, expect, it } from "vitest";
import { explanationLabels } from "./trade-explanation";

describe("explanationLabels", () => {
  it("tells a short as sold first and bought back later", () => {
    expect(explanationLabels("short")).toEqual({
      toggle: "why Pulse sold this short",
      why: "Why Pulse sold it short",
      plan: "When it will buy it back",
    });
  });

  it("tells a long as a purchase that is later sold", () => {
    expect(explanationLabels("long")).toEqual({
      toggle: "why Pulse bought this",
      why: "Why Pulse bought it",
      plan: "When it will sell",
    });
  });
});
