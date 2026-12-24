import type { QueueIntent } from "../shared/contract";
import { send } from "../shared/runner";

export const act = (intent: QueueIntent) => send({ queue: intent });
