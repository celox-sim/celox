# @celox-sim/vite-plugin

Vite and Vitest plugin for the [Celox](https://github.com/celox-sim/celox) RTL simulator.
Import `.veryl` modules directly in TypeScript with generated port and hierarchy type definitions.

[Vite Plugin Guide](https://celox-sim.github.io/celox/guide/vite-plugin) ·
[Getting Started](https://celox-sim.github.io/celox/guide/getting-started) ·
[GitHub](https://github.com/celox-sim/celox)

## Install

```bash
npm add -D @celox-sim/celox @celox-sim/vite-plugin vitest
```

## Usage

```typescript
// vitest.config.ts
import { defineConfig } from "vitest/config";
import celox from "@celox-sim/vite-plugin";

export default defineConfig({
  plugins: [celox()],
});
```

Add `.celox/` to `.gitignore` and configure `"allowArbitraryExtensions": true` and `"rootDirs": ["src", ".celox/src"]` in `tsconfig.json`. See the [Getting Started guide](https://celox-sim.github.io/celox/guide/getting-started) for the full setup.
