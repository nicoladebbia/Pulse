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
  /** The price the broker stop holds now, if known. */
  brokerStopPrice?: number | null;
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
      const held = p.brokerStopPrice;
      // A broker stop is never loosened, so one set when the trailing stop was
      // tighter can stay past the hard stop after the ATR widens.
      if (
        held != null &&
        Number.isFinite(held) &&
        Math.abs(held - p.hardStopPrice) >
          Math.max(0.02, p.hardStopPrice * 0.005) &&
        (p.short ? held < p.hardStopPrice : held > p.hardStopPrice)
      ) {
        return (
          `${lead} It stays where an earlier, tighter trailing stop put it, because it is never loosened; ` +
          `today's trailing stop (${money(trailing)}) and the hard stop (${money(p.hardStopPrice)}) are both further away. It ${moves}.`
        );
      }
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
