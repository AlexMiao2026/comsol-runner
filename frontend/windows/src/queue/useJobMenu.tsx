import { useCallback, useState, type KeyboardEvent, type MouseEvent } from "react";
import type { QueueControls } from "../shared/contract";
import { JobMenu } from "../shared/JobMenu";
import { send } from "../shared/runner";

export function inspect(id: string) {
  send({ jobs: { inspect: { id } } });
}

export function useRunMenu() {
  const [opened, setOpened] = useState<{ at: { x: number; y: number }; controls: QueueControls | null; id: string }>();
  const show = useCallback((id: string, controls: QueueControls | null, x: number, y: number) =>
    setOpened({ at: { x, y }, controls, id }), []);
  const menu = opened && <JobMenu at={opened.at} target={opened.controls?.target ?? opened.id}
    expected={opened.controls?.expected ?? ""} fields={opened.controls?.fields ?? []}
    inspect={() => inspect(opened.id)} close={() => setOpened(undefined)} />;
  return { show, menu };
}

export function useJobMenu(inspectId: string, controls: QueueControls | null) {
  const { show, menu } = useRunMenu();
  // A batch row can preview a single run while its fields still edit the waiting group.
  const open = (x: number, y: number) => show(inspectId, controls, x, y);
  const triggers = {
    onContextMenu(event: MouseEvent) {
      event.preventDefault();
      open(event.clientX, event.clientY);
    },
    onKeyDown(event: KeyboardEvent) {
      if (event.key !== "ContextMenu" && !(event.shiftKey && event.key === "F10")) return;
      event.preventDefault();
      const box = (event.target as Element).getBoundingClientRect();
      open(box.left, box.bottom);
    },
  };
  return { triggers, menu };
}
