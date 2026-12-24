import { useState, type KeyboardEvent, type MouseEvent } from "react";
import type { QueueControls } from "../shared/contract";
import { JobMenu } from "../shared/JobMenu";
import { send } from "../shared/runner";

export function inspect(id: string) {
  send({ jobs: { inspect: { id } } });
}

export function useJobMenu(inspectId: string, controls: QueueControls | null) {
  const [at, setAt] = useState<{ x: number; y: number }>();
  // A batch row can preview a single run while its fields still edit the waiting group.
  const target = controls?.target ?? inspectId;
  const triggers = {
    onContextMenu(event: MouseEvent) {
      event.preventDefault();
      setAt({ x: event.clientX, y: event.clientY });
    },
    onKeyDown(event: KeyboardEvent) {
      if (event.key !== "ContextMenu" && !(event.shiftKey && event.key === "F10")) return;
      event.preventDefault();
      const box = (event.target as Element).getBoundingClientRect();
      setAt({ x: box.left, y: box.bottom });
    },
  };
  const menu = at && <JobMenu at={at} target={target} fields={controls?.fields ?? []}
    inspect={() => inspect(inspectId)} close={() => setAt(undefined)} />;
  return { triggers, menu };
}
