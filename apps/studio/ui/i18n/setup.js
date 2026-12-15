// Registers the Studio's texts with the shared lookup (imported first in main.js).
import { registerTables } from "../shared/i18n/index.js";
import EN from "./en.js";

registerTables({ en: EN });
