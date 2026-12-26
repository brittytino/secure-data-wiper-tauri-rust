import { defineConfig } from "vite";

// Vercel gives the address at build time; link previews need a full one
const host = process.env.VERCEL_PROJECT_PRODUCTION_URL;

export default defineConfig({
  plugins: [{
    name: "origin",
    transformIndexHtml: (html) => html.replaceAll("%ORIGIN%", host ? `https://${host}` : ""),
  }],
  build: { target: "es2022", chunkSizeWarningLimit: 700 },
});
