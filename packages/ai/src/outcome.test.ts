import type {
  BetaContentBlock,
  BetaStopReason,
} from "@anthropic-ai/sdk/resources/beta/messages/messages";
import { describe, expect, it } from "vitest";
import { type NextStep, nextStep } from "./outcome";

const TEXT = [
  { type: "text", text: "Half an " },
  { type: "text", text: "answer", citations: null },
] as BetaContentBlock[];
const CALL = [
  ...TEXT,
  { type: "tool_use", id: "toolu_1", name: "t", input: {} },
] as BetaContentBlock[];

const text = "Half an answer";
const done: NextStep = { kind: "done", text };
const refused: NextStep = { kind: "refused" };
const goOn: NextStep = { kind: "continue" };

describe("nextStep", () => {
  /** Stop reason, the step with a tool call, the step without one. */
  const table: Record<
    BetaStopReason,
    [NextStep | "truncated", NextStep | "truncated"]
  > = {
    end_turn: ["truncated", done],
    stop_sequence: ["truncated", done],
    tool_use: [goOn, "truncated"],
    max_tokens: ["truncated", "truncated"],
    model_context_window_exceeded: ["truncated", "truncated"],
    refusal: [refused, refused],
    pause_turn: ["truncated", "truncated"],
    compaction: ["truncated", "truncated"],
  };
  const rows = Object.entries({
    ...table,
    // Never at the end of a stream, but the type allows it.
    null: ["truncated", "truncated"],
    // A reason newer than the SDK.
    later_reason: ["truncated", "truncated"],
  } as typeof table).map(
    ([reason, steps]) =>
      [reason === "null" ? null : reason, ...steps] as [
        BetaStopReason | null,
        NextStep | "truncated",
        NextStep | "truncated",
      ],
  );

  it.each(rows)("%s", (stopReason, withCall, without) => {
    const cut = { kind: "truncated", stopReason, text };
    const step = (content: BetaContentBlock[]) =>
      nextStep({ content, stop_reason: stopReason }, false);
    expect(step(CALL)).toEqual(withCall === "truncated" ? cut : withCall);
    expect(step(TEXT)).toEqual(without === "truncated" ? cut : without);
  });

  it("ends at the last turn only if the model still wants a tool", () => {
    expect(nextStep({ content: CALL, stop_reason: "tool_use" }, true)).toEqual({
      kind: "iteration_limit",
    });
    expect(nextStep({ content: TEXT, stop_reason: "end_turn" }, true)).toEqual(
      done,
    );
  });
});
