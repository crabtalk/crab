import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";
import { viteSingleFile } from "vite-plugin-singlefile";

export default defineConfig({
  plugins: [react(), viteSingleFile()],
  build: {
    rolldownOptions: { input: "message.html" },
    // Browsers with `light-dark()`, which follows the theme the host applies;
    // an older target rewrites it to follow the OS theme.
    cssTarget: ["chrome123", "edge123", "firefox120", "safari17.5"],
  },
});
