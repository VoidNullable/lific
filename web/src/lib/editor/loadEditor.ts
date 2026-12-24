// CodeMirror and the editor around it live in their own chunk. Anyone who can
// edit has it fetched while the app is idle, or as soon as a body mounts;
// read-only visits never fetch it.

import { part } from "../parts/part";

const editor = part(() => import("./cm/index"));

export const loadEditor = editor.need;
export const editorReady = () => editor.ready() !== null;
/** For App to fetch once nothing else is loading. */
export const editorPart = editor;
