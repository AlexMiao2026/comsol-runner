import type { QueueIntent } from "./contract";
import { send } from "./runner";

export const act = (intent: QueueIntent) => send({ queue: intent });
