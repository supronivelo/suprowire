import { defineConfig } from "astro/config";
import starlight from "@astrojs/starlight";
import { base, groups } from "./navigation.mjs";

export default defineConfig({
  site: "https://docs.suprowire.dev",
  base,
  outDir: base === "/" ? "./dist" : "./preview",
  output: "static",
  trailingSlash: "always",
  integrations: [
    starlight({
      title: "SuproWire Docs",
      favicon: "/suprowire.svg",
      expressiveCode: { shiki: { langAlias: { caddyfile: "text" } } },
      defaultLocale: "root",
      locales: {
        root: { label: "English", lang: "en" },
        cs: { label: "Čeština", lang: "cs" },
        de: { label: "Deutsch", lang: "de" },
      },
      social: [{ icon: "github", label: "GitHub", href: "https://github.com/supronivelo/suprowire" }],
      customCss: ["./src/brand.css"],
      components: {
        SiteTitle: "./src/SiteTitle.astro",
        Hero: "./src/Hero.astro",
        Footer: "./src/Footer.astro",
      },
      sidebar: groups.map(({ label, cs, de, pages }) => ({
        label,
        translations: { cs, de },
        items: pages.map(({ slug, label, cs, de }) => ({ slug, label, translations: { cs, de } })),
      })),
    }),
  ],
});
