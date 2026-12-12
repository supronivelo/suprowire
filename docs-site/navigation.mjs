// Only files listed here (and the Czech guide) become public documentation.
export const groups = [
  {
    label: "Get started", cs: "Začínáme",
    pages: [
      { slug: "", label: "Home", cs: "Úvod" },
      { slug: "overview", label: "How it works", cs: "Jak to funguje", file: "README.md" },
      { slug: "cloud", label: "SuproWire Cloud", cs: "SuproWire Cloud", file: "docs/cloud.md", translation: "docs/cloud.cs.md" },
      { slug: "start", label: "Connect a chat", cs: "Připojení chatu", file: "docs/start.md" },
      { slug: "invitations", label: "Invite a teammate", cs: "Pozvání kolegy", file: "docs/invitations.md" },
      { slug: "agents", label: "Agents and delivery", cs: "Agenti a doručování", file: "docs/agents.md" },
    ],
  },
  {
    label: "Self-hosting", cs: "Vlastní server",
    pages: [
      { slug: "operations", label: "Server administration", cs: "Správa serveru", file: "docs/operations.md" },
      { slug: "cloudflare", label: "Cloudflare Workers", cs: "Cloudflare Workers (EN)", file: "cloudflare/README.md" },
      { slug: "upgrade", label: "Upgrades", cs: "Aktualizace", file: "docs/upgrade.md" },
    ],
  },
  {
    label: "Reference", cs: "Technické informace",
    pages: [
      { slug: "api", label: "WebSocket and HTTP API", cs: "WebSocket a HTTP API (EN)", file: "docs/api.md" },
      { slug: "security", label: "Security", cs: "Bezpečnost (EN)", file: "SECURITY.md" },
      { slug: "contributing", label: "Contributing", cs: "Vývoj projektu (EN)", file: "CONTRIBUTING.md" },
    ],
  },
];

export const base = process.env.DOCS_PREVIEW === "1" ? "/docs/" : "/";
