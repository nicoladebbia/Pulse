import { describe, expect, it } from "vitest";
import { entryReason, journalText, parseTradeReason } from "./trade-reason";

const zero = { government: 0, insider: 0, institutional: 0, news: 0, patent: 0, political: 0, search: 0, supply_chain: 0 };
const profile = (p: object) => JSON.stringify({ ...zero, stories: [], ...p });
const auto = (json: string) => {
  const r = parseTradeReason(json);
  if (r?.kind !== "auto") throw new Error(`not an automatic trade: ${JSON.stringify(r)}`);
  return r;
};

describe("what opened a trade", () => {
  it("names the director's buy, also when no story was stored with it", () => {
    const stories = [{ headline: "KRASNOW TODD filed insider transaction report (Form 4)", source: "SEC EDGAR 4" }];
    for (const json of [profile({ trigger: "insider_director_buy" }), profile({ trigger: "insider_director_buy", stories })]) {
      expect(entryReason(auto(json))).toBe("because an outside director bought shares");
    }
  });

  it("names the other events", () => {
    expect(entryReason(auto(profile({ trigger: "news_surprise" })))).toBe("because the tone of its news changed sharply");
    expect(entryReason(auto(profile({ trigger: "insider_cluster" })))).toBe("because several insiders bought shares");
  });

  it("never calls a kind it does not know convergence", () => {
    for (const trigger of ["earnings_beat", "constructor"]) {
      const r = auto(profile({ trigger }));
      expect(entryReason(r)).toBe(`because of a “${trigger.replace("_", " ")}” signal`);
      expect(r.event?.rule).toBeNull();
    }
  });

  it("keeps convergence, named or from before triggers were stored, without the zero-weight signals", () => {
    for (const p of [{ trigger: "convergence" }, {}]) {
      const r = auto(profile({ ...p, government: 0.6, news: 0.82, institutional: 0.9, supply_chain: 0.9 }));
      expect(r.event).toBeNull();
      expect(entryReason(r)).toBe("on signal convergence: news 82% · government 60%");
    }
  });

  it("leaves no dangling colon when a convergence trade stored no scores", () => {
    expect(entryReason(auto(profile({ stories: ["A headline"] })))).toBe("on signal convergence");
    expect(parseTradeReason(profile({}))).toBeNull();
  });

  it("still tells manual and imported trades apart", () => {
    expect(parseTradeReason('{"source":"manual","confidence":0.5}')).toEqual({ kind: "manual" });
    expect(parseTradeReason('{"source":"reconciled"}')).toEqual({ kind: "reconciled" });
    expect(parseTradeReason("not json")).toBeNull();
  });
});

describe("journalText", () => {
  const note = "Entered DraftKings short on 2026-10-09 at $19.63 driven by convergence signals. Position size: $805.";

  it("gives an event trade its own reason", () => {
    expect(journalText(note, profile({ trigger: "news_surprise" }))).toBe(
      "Entered DraftKings short on 2026-10-09 at $19.63 because the tone of its news changed sharply. Position size: $805.",
    );
  });

  it("leaves every other note as it was written", () => {
    expect(journalText(note, profile({ stories: ["A headline"] }))).toBe(note);
    expect(journalText(note, null)).toBe(note);
    expect(journalText("Closed by hand.", profile({ trigger: "news_surprise" }))).toBe("Closed by hand.");
  });
});
