import { describe, expect, it } from "vitest";
import { exitLabel, moneyNote, tradeMoney } from "./whole-trade";
import type { WholeTrade } from "$lib/tauri/types";

// The trade the tester saw: about $9,503 in, sold in three parts, $117 left before the last sale.
const acn = {
  status: "stopped_out",
  position_size: 116.99,
  exit_price: 239.754,
};
const whole: WholeTrade = {
  invested: 9503.1,
  exit_price: 227.17,
  sales: 3,
  estimated: false,
};

describe("whole trade on a trade card", () => {
  it("shows the money first put in and the average of every sale", () => {
    const m = tradeMoney(acn, whole);
    expect(m.invested).toBe(9503.1);
    expect(exitLabel("long", m)).toBe("Sold in 3 parts @ avg $227.17");
    expect(moneyNote(m)).toBe(
      "Average of the 3 sales, weighted by shares. The last one was at $239.75.",
    );
  });

  it("keeps the stored figures without whole-trade ones, and for open trades", () => {
    const m = tradeMoney(acn, undefined);
    expect([m.invested, m.exitPrice, m.parts]).toEqual([116.99, 239.754, null]);
    expect(exitLabel("long", m)).toBe("Sold @ $239.75");
    expect(moneyNote(m)).toBeUndefined();
    const open = tradeMoney(
      { status: "open", position_size: 500, exit_price: null },
      whole,
    );
    expect([open.invested, exitLabel("long", open)]).toEqual([500, null]);
  });

  it("says a single sale plainly and a short was bought back", () => {
    const m = tradeMoney(
      { status: "closed", position_size: 1000, exit_price: 110 },
      { invested: 1000, exit_price: 110, sales: 1, estimated: false },
    );
    expect(exitLabel("long", m)).toBe("Sold @ $110.00");
    const s = tradeMoney(acn, { ...whole, exit_price: 46.5, sales: 2 });
    expect(exitLabel("short", s)).toBe("Bought back in 2 parts @ avg $46.50");
  });

  it("marks an estimate for an old trade with no sales on record", () => {
    const m = tradeMoney(
      { status: "closed", position_size: 85.53, exit_price: 105.41 },
      { invested: 4102.91, exit_price: 105.41, sales: 0, estimated: true },
    );
    expect(m.approx).toBe(true);
    expect(exitLabel("long", m)).toBe("Sold @ $105.41");
    expect(moneyNote(m)).toContain("Estimated");
  });
});
