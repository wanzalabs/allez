import type { NextConfig } from "next";

const config: NextConfig = {
  reactStrictMode: true,
  // The workspace packages ship ESM with types; no transpiling needed.
};

export default config;
