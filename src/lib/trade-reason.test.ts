import { describe, expect, it } from "vitest";
import { bullThesisSentence } from "./trade-reason";

describe("the sentence of the AI take on a position card", () => {
  it("is the second one", () => {
    expect(bullThesisSentence("It fired. It means more. Unproven.")).toBe(
      "It means more.",
    );
    expect(bullThesisSentence("Only one")).toBe("Only one");
  });

  it("is not cut at initials, company names or figures", () => {
    const take =
      "Pulse bought because Thamodaran Dhamu R., a director of StoneX Group Inc. (SNEX), and Mudick Stephanie B. of Eaton Corp. paid about $95,750.50 for shares. " +
      "Pulse treats a purchase by a director of StoneX Group Inc. as bullish. The edge is weak.";
    expect(bullThesisSentence(take)).toBe(
      "Pulse treats a purchase by a director of StoneX Group Inc. as bullish.",
    );
  });

  it("starts after a first sentence that ends with a company name", () => {
    expect(
      bullThesisSentence(
        "A director bought shares of StoneX Group Inc. The system treats this as bullish. The edge is weak.",
      ),
    ).toBe("The system treats this as bullish.");
  });
});
