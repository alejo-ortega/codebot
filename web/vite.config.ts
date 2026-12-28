import { defineConfig } from "vite";
export default defineConfig({
  build: {
    assetsInlineLimit: 100000,
    rolldownOptions: {
      output: { entryFileNames: "app.js", assetFileNames: "app.[ext]" },
    },
  },
});
