// How one turn of the agent loop ends: a pure function from the turn's stop reason and
// content to the outcome of the run, or to "go on".
import type { BetaMessage } from "@anthropic-ai/sdk/resources/beta/messages/messages";

export type AgentOutcome =
  /** The model finished its answer. */
  | { kind: "done"; text: string }
  /** The model declined (`stop_reason: "refusal"`), also after any fallback. */
  | { kind: "refused" }
  /**
   * The turn ended before the model was done (`max_tokens`, context window …). `text` is
   * the answer so far. A tool call in that turn may be cut off; it was not run.
   */
  | { kind: "truncated"; stopReason: string | null; text: string }
  /** The loop reached its last turn while the model still wanted tools. */
  | { kind: "iteration_limit" };

/** What the loop does after a turn: run the turn's tools and go on, or end. */
export type NextStep = { kind: "continue" } | AgentOutcome;

/**
 * Decides what follows a finished turn. Only `tool_use` may run tools: a refusal can cut
 * a tool call off mid-input, and a cut-off input can still pass validation. Only a
 * natural stop without a tool call is `done`.
 */
export function nextStep(
  message: Pick<BetaMessage, "content" | "stop_reason">,
  lastTurn: boolean,
): NextStep {
  const stopReason = message.stop_reason;
  const text = message.content
    .flatMap((block) => (block.type === "text" ? [block.text] : []))
    .join("");
  const hasToolCall = message.content.some(
    (block) => block.type === "tool_use",
  );
  const truncated: NextStep = { kind: "truncated", stopReason, text };
  switch (stopReason) {
    case "end_turn":
    case "stop_sequence":
      return hasToolCall ? truncated : { kind: "done", text };
    case "tool_use":
      if (!hasToolCall) return truncated;
      // The tools of the last turn would run, but the model would never see their
      // results: a change would happen outside the dialogue.
      return lastTurn ? { kind: "iteration_limit" } : { kind: "continue" };
    case "refusal":
      return { kind: "refused" };
    case "max_tokens":
    case "model_context_window_exceeded":
      return truncated;
    // The client asks for neither server tools nor compaction, so there is nothing to
    // go on with. A client that does must answer these with "continue".
    case "pause_turn":
    case "compaction":
    case null:
      return truncated;
    default:
      return unknownReason(stopReason, truncated);
  }
}

/**
 * A stop reason of the SDK's type without a case above fails the typecheck here
 * (`never`). One that the API adds later still arrives at run time and ends the run.
 */
function unknownReason(_reason: never, truncated: NextStep): NextStep {
  return truncated;
}
