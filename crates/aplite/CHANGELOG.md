# Changelog

## [0.2.0](https://github.com/celox-sim/celox/compare/aplite-v0.1.0...aplite-v0.2.0) (2026-12-12)


### ⚠ BREAKING CHANGES

* **aplite:** sample projected scalar models uniformly by exact counts ([#5560](https://github.com/celox-sim/celox/issues/5560))
* **aplite:** construct seeded scalar models before CDCL ([#5559](https://github.com/celox-sim/celox/issues/5559))
* **aplite:** sample projected scalar models uniformly by exact counts
* **aplite:** construct seeded scalar models before CDCL

### Features

* **aplite:** construct seeded scalar models before CDCL ([72bbcb0](https://github.com/celox-sim/celox/commit/72bbcb0f00d0c3e1bb3705d48e4998fd92f1e351))
* **aplite:** construct seeded scalar models before CDCL ([#5559](https://github.com/celox-sim/celox/issues/5559)) ([b2385e2](https://github.com/celox-sim/celox/commit/b2385e2f647e9aff132d550f649dd050bc3789b7))
* **aplite:** sample projected scalar models uniformly by exact counts ([9a1121d](https://github.com/celox-sim/celox/commit/9a1121d09823dbd9460d1e0023018be41c001503))
* **aplite:** sample projected scalar models uniformly by exact counts ([#5560](https://github.com/celox-sim/celox/issues/5560)) ([ed02c55](https://github.com/celox-sim/celox/commit/ed02c55982dd33549c79b255de6c6baa7e4c0b8a))

## 0.1.0 (2026-10-26)


### Features

* **aplite:** add reproducible seeded scalar model search ([3c53fe3](https://github.com/celox-sim/celox/commit/3c53fe3845528ef9e2958ab3abed71a2dd028691))
* **aplite:** add reproducible seeded scalar model search ([#2168](https://github.com/celox-sim/celox/issues/2168)) ([ad322c5](https://github.com/celox-sim/celox/commit/ad322c5002250f98ca1959458b112f93eba85f6d))
* **aplite:** extract an independently versioned finite solver ([e65a817](https://github.com/celox-sim/celox/commit/e65a817efad0815a93f50e723b4d67217f74f365))
* **aplite:** extract an independently versioned finite solver ([#2167](https://github.com/celox-sim/celox/issues/2167)) ([6b3e8b4](https://github.com/celox-sim/celox/commit/6b3e8b4e1a3b5745c1418c9c7fe6cd747dd4dad0))
* **aplite:** generate approximate projected sample batches ([7c9ef1c](https://github.com/celox-sim/celox/commit/7c9ef1c2556121c02ed2431b0849d4f71cb9fc86))
* **aplite:** generate approximate projected sample batches ([#2184](https://github.com/celox-sim/celox/issues/2184)) ([5bcd11f](https://github.com/celox-sim/celox/commit/5bcd11f0a70f5060a96e5c006974a9068d202000))
* **aplite:** query bounded projected XOR cells ([c2a33b9](https://github.com/celox-sim/celox/commit/c2a33b9581709847768eb5ad13811d2959fe7e5b))
* **aplite:** query bounded projected XOR cells ([#2177](https://github.com/celox-sim/celox/issues/2177)) ([8a57393](https://github.com/celox-sim/celox/commit/8a57393985b9d3a5b2ab262d313d9764b32823df))
* **aplite:** reuse compiled queries with temporary assumptions ([e8aec71](https://github.com/celox-sim/celox/commit/e8aec711eeb131c130b068520c3d0f3e1c9ee9cf))
* **aplite:** reuse compiled queries with temporary assumptions ([#2175](https://github.com/celox-sim/celox/issues/2175)) ([8bb3cd8](https://github.com/celox-sim/celox/commit/8bb3cd816a7323dc0a29b165a759e8f9d904c25d))


### Performance Improvements

* **aplite:** reduce affine XOR rows before bit blasting ([52daeac](https://github.com/celox-sim/celox/commit/52daeacbb6a769b368415f114f7b16857ddc6efd))
* **aplite:** reduce affine XOR rows before bit blasting ([#2183](https://github.com/celox-sim/celox/issues/2183)) ([bf99b03](https://github.com/celox-sim/celox/commit/bf99b03bb77e53688d14433eb75d91048c79c002))

## Changelog

## Unreleased

- Extract the existing finite solver and expression IR from lydite without changing its algorithms.
