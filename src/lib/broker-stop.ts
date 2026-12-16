// Which exit level the stop held at Alpaca is tracking, in plain words, for
// the trade page's "Stop at Alpaca" row.
//
// The broker stop mirrors `position_management::stop_level_from_with` (longs)
// and `cover_stop_level_from` (shorts): with an ATR it is the trailing stop,
// but never further from the entry than the hard stop; without an ATR it is the
// fixed stop. A director buy's trailing stop (6x ATR) often sits far under its
// -30% hard stop, and then the broker holds the hard stop, not the trailing one.

export type BrokerStopBasis = "trailing" | "hard" | "fixed";

export interface BrokerStopInput {
  short: boolean;
  noAtrFallback: boolean;
  liveTrailingStop: number | null;
  hardStopPrice: number;
}

/** The level the broker stop follows right now. */
export function brokerStopBasis(p: BrokerStopInput): BrokerStopBasis {
  if (
    p.noAtrFallback ||
    p.liveTrailingStop === null ||
    !Number.isFinite(p.liveTrailingStop)
  )
    return "fixed";
  // Long: the stop is max(trailing, hard). Short: min(trailing, hard).
  const trailingIsLooser = p.short
    ? p.liveTrailingStop >= p.hardStopPrice
    : p.liveTrailingStop <= p.hardStopPrice;
  return trailingIsLooser ? "hard" : "trailing";
}

function money(v: number): string {
  return (
    "$" +
    v.toLocaleString("en-US", {
      minimumFractionDigits: 2,
      maximumFractionDigits: 2,
    })
  );
}

/** The sentence after the broker stop's price. */
export function brokerStopNote(p: BrokerStopInput): string {
  const kind = p.short ? "buy-stop" : "sell-stop";
  const acts = p.short ? "buys the shares back" : "sells";
  const lead = `A real GTC ${kind} held by the broker, so it ${acts} even when Pulse isn't running.`;
  const moves = p.short ? "only moves down" : "only moves up";
  switch (brokerStopBasis(p)) {
    case "fixed":
      return `${lead} With no ATR data it sits at the fixed stop shown above.`;
    case "hard": {
      const trailing = p.liveTrailingStop ?? 0;
      const side = p.short ? "above" : "below";
      const past = p.short ? "falls below" : "climbs above";
      return (
        `${lead} It sits at the hard stop (${money(p.hardStopPrice)}): the trailing stop (${money(trailing)}) is ${side} it, ` +
        `so it has no effect yet. The broker stop starts following the trailing stop once that ${past} ${money(p.hardStopPrice)}, ` +
        `and it ${moves}.`
      );
    }
    case "trailing":
      return `${lead} It follows the trailing stop below and ${moves}.`;
  }
}
