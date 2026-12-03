import type { PaperTrade, WholeTrade } from "$lib/tauri/types";

/** The money in and the exit a trade card shows. A closed trade sold in parts stores only what
 * was left before its last sale and that sale's price ("$117 invested" next to +$2,142);
 * `whole` (from `get_whole_trades`) has the money first put in and the average of every sale. */
export interface TradeMoney {
  invested: number;
  /** `invested` is an estimate: an old trade whose earlier sales were not recorded. */
  approx: boolean;
  exitPrice: number | null;
  /** How many sales closed it, when more than one. */
  parts: number | null;
  /** The last sale's own price, when the exit shown is an average. */
  lastExitPrice: number | null;
}

export function tradeMoney(
  trade: Pick<PaperTrade, "status" | "position_size" | "exit_price">,
  whole: WholeTrade | undefined,
): TradeMoney {
  if (
    !whole ||
    trade.status === "open" ||
    !Number.isFinite(whole.invested) ||
    whole.invested <= 0
  ) {
    return {
      invested: trade.position_size,
      approx: false,
      exitPrice: trade.exit_price,
      parts: null,
      lastExitPrice: null,
    };
  }
  const parts = whole.sales > 1 ? whole.sales : null;
  return {
    invested: whole.invested,
    approx: whole.estimated,
    exitPrice: whole.exit_price,
    parts,
    lastExitPrice: parts ? trade.exit_price : null,
  };
}

const dollars = (v: number) => `$${v.toFixed(2)}`;

/** "Sold @ $227.17", or "Sold in 3 parts @ avg $227.17" ("Bought back" for a short). */
export function exitLabel(direction: string, m: TradeMoney): string | null {
  if (m.exitPrice === null) return null;
  const verb = direction === "short" ? "Bought back" : "Sold";
  return m.parts
    ? `${verb} in ${m.parts} parts @ avg ${dollars(m.exitPrice)}`
    : `${verb} @ ${dollars(m.exitPrice)}`;
}

/** Hover text that says what the figures are, when they are not a single fill. */
export function moneyNote(m: TradeMoney): string | undefined {
  if (m.approx) {
    return "Estimated: this older trade's earlier sales were not recorded, so the amount comes from its profit and percentage.";
  }
  if (m.parts && m.lastExitPrice !== null) {
    return `Average of the ${m.parts} sales, weighted by shares. The last one was at ${dollars(m.lastExitPrice)}.`;
  }
  return undefined;
}
