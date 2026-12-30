/** The headings around a trade's plain-language account: a short is sold first and bought back later. */
export function explanationLabels(direction: string): {
  toggle: string;
  why: string;
  plan: string;
} {
  return direction === "short"
    ? {
        toggle: "why Pulse sold this short",
        why: "Why Pulse sold it short",
        plan: "When it will buy it back",
      }
    : {
        toggle: "why Pulse bought this",
        why: "Why Pulse bought it",
        plan: "When it will sell",
      };
}
