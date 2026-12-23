// CodeMirror and the editor around it live in their own chunk. Anyone who can
// edit a body starts loading it as soon as the body mounts; read-only visits
// never fetch it.

import { part } from "../parts/part";

const editor = part(() => import("./cm/index"));

export const loadEditor = editor.need;
