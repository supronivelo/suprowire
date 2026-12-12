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
      },
      social: [{ icon: "github", label: "GitHub", href: "https://github.com/supronivelo/suprowire" }],
      customCss: ["./src/brand.css"],
      components: {
        SiteTitle: "./src/SiteTitle.astro",
        Hero: "./src/Hero.astro",
        Footer: "./src/Footer.astro",
      },
      sidebar: groups.map(({ label, cs, pages }) => ({
        label,
        translations: { cs },
        items: pages.map(({ slug, label, cs }) => ({ slug, label, translations: { cs } })),
      })),
    }),
  ],
});
