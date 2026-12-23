import type { Metadata, Viewport } from "next";
// Keep builds independent of the Google Fonts service.
import "@fontsource-variable/space-grotesk";
import "@fontsource-variable/dm-sans";
import "./globals.css";

export const metadata: Metadata = {
  metadataBase: new URL("https://lific.dev"),
  applicationName: "Lific",
  title: "Lific · An issue tracker for prolific agents",
  description:
    "A free, self-hosted issue tracker built for coding agents. Single binary, native MCP. Plans and issues live on your server instead of in the context window, so work outlives the session.",
  // NOTE: no `alternates.canonical` here. Metadata is inherited by every
  // route; a site-wide canonical of "/" would tell crawlers all docs pages
  // are duplicates of the homepage. Each page sets its own canonical.
  openGraph: {
    title: "Lific · An issue tracker for prolific agents",
    description:
      "An issue tracker built for coding agents. Plans and issues live on your server instead of in the context window, so work outlives the session.",
    url: "https://lific.dev",
    siteName: "Lific",
    type: "website",
    images: [
      {
        url: "/og.png",
        width: 2400,
        height: 1260,
        alt: "Lific, an issue tracker for you and your coding agents, beside a project's overview",
      },
    ],
  },
  twitter: {
    card: "summary_large_image",
    title: "Lific · An issue tracker for prolific agents",
    description:
      "An issue tracker built for coding agents. Plans and issues live on your server instead of in the context window.",
    images: ["/og.png"],
  },
};

export const viewport: Viewport = {
  themeColor: "#0d1110",
};

export default function RootLayout({
  children,
}: Readonly<{
  children: React.ReactNode;
}>) {
  return (
    <html
      lang="en"
      // `dark` is permanent: the site has one (dark) theme, and the
      // fumadocs styles on /docs key their dark palette off this class.
      className="dark h-full antialiased"
    >
      <body className="min-h-full flex flex-col">
        {/* Reveal gates content behind JS; without it, show everything. */}
        <noscript>
          <style>{`.reveal-pending{opacity:1}`}</style>
        </noscript>
        {children}
      </body>
    </html>
  );
}
