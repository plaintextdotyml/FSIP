// Registers the client's texts with the shared lookup. Imported first in main.js,
// so every module sees the full table.
import { registerTables } from "../shared/i18n/index.js";
import EN from "./en.js";

registerTables({ en: EN });
