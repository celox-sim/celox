# Changelog

## [0.3.0](https://github.com/celox-sim/celox/compare/aplite-v0.2.2...aplite-v0.3.0) (2026-12-26)


### Features

* **aplite:** add bit-vector division/remainder and align SV uniform fast paths ([5c68293](https://github.com/celox-sim/celox/commit/5c68293933edd557207ab7f52dcc52444f9b0c1b))
* **aplite:** add bit-vector division/remainder and align SV uniform fast paths ([#6997](https://github.com/celox-sim/celox/issues/6997)) ([d58bd8a](https://github.com/celox-sim/celox/commit/d58bd8afed542c9c3a128980cf99699a5d16d32b))


### Bug Fixes

* **aplite:** preserve derived definitions across UniformCache hits ([8a5cdd9](https://github.com/celox-sim/celox/commit/8a5cdd90c10b63bdf5b37e757d2d394a0b3150af))
* **aplite:** preserve derived definitions across UniformCache hits ([#6973](https://github.com/celox-sim/celox/issues/6973)) ([46ae764](https://github.com/celox-sim/celox/commit/46ae7644fe47e60682c6e82af72546ce7af105da))


### Performance Improvements

* **aplite:** add exact preprocessing, treewidth decomposition, CDCL Decision-DNNF compiler, and complement engine ([bdaaf67](https://github.com/celox-sim/celox/commit/bdaaf67477ae20c6a7a9eda5750a89465f38c72b))
* **aplite:** add exact preprocessing, treewidth decomposition, CDCL Decision-DNNF compiler, and complement engine ([#6957](https://github.com/celox-sim/celox/issues/6957)) ([8a03f1a](https://github.com/celox-sim/celox/commit/8a03f1add34aeec905865114daecaffcf4388cc5))
* **aplite:** add high-treewidth small all-decision bitset DPLL and TW-DP engine ([23c0fd0](https://github.com/celox-sim/celox/commit/23c0fd03340d3199b0757ac8880d83ab58b0b43a))
* **aplite:** add high-treewidth small all-decision bitset DPLL and TW-DP engine ([#6959](https://github.com/celox-sim/celox/issues/6959)) ([ac53ae3](https://github.com/celox-sim/celox/commit/ac53ae32e50d7a89e5bba97db5549501e574671a))
* **aplite:** add order-ideal exact sampler for partial-order constraints ([271ea60](https://github.com/celox-sim/celox/commit/271ea6056ef257af97f55095c9ce5b7f45323067))
* **aplite:** add order-ideal exact sampler for partial-order constraints ([#6981](https://github.com/celox-sim/celox/issues/6981)) ([4a6151c](https://github.com/celox-sim/celox/commit/4a6151c7f37bc5c805fac94fe55bbf527341822e))
* **aplite:** add specialized exact engines for 2-SAT, monotone, clause-cut, twin-cut, and small CNFs ([716e220](https://github.com/celox-sim/celox/commit/716e220795dd9b1d608eee4396fdd7548121f980))
* **aplite:** add specialized exact engines for 2-SAT, monotone, clause-cut, twin-cut, and small CNFs ([#6958](https://github.com/celox-sim/celox/issues/6958)) ([1681053](https://github.com/celox-sim/celox/commit/1681053079ea0ed51cd62c6908a64cbb46a3dd6a))
* **aplite:** cluster coupled bit-vector inputs by word-level atoms ([780a5c0](https://github.com/celox-sim/celox/commit/780a5c0217b9690091849c12fcdce4e50b1b5796))
* **aplite:** cluster coupled bit-vector inputs by word-level atoms ([#6983](https://github.com/celox-sim/celox/issues/6983)) ([34f8af6](https://github.com/celox-sim/celox/commit/34f8af63e4bc14105ca855d2012630ee7e1ea516))
* **aplite:** improve bucket propagation and dynamic diagram sifting ([aa6b61a](https://github.com/celox-sim/celox/commit/aa6b61aa2d98a0fa045eba83986f8064b3de2867))
* **aplite:** improve bucket propagation and dynamic diagram sifting ([#6956](https://github.com/celox-sim/celox/issues/6956)) ([24c7096](https://github.com/celox-sim/celox/commit/24c7096c71251b6ab58507fac0b08107bf9be58b))
* **aplite:** propagate unsigned bit-vector intervals before diagram construction ([d01da1e](https://github.com/celox-sim/celox/commit/d01da1e1a28040b0aa62a73f1f58a0a483ceaadb))
* **aplite:** propagate unsigned bit-vector intervals before diagram construction ([#6982](https://github.com/celox-sim/celox/issues/6982)) ([e712978](https://github.com/celox-sim/celox/commit/e7129780e51e5f82e2b129a662f2af7b8c4fb1fb))
* **aplite:** split small-domain projected bit-vector factors in UniformSampler ([4f1a6e3](https://github.com/celox-sim/celox/commit/4f1a6e3a6d3f74a0292215fe1b63fe5d2e7ac351))
* **aplite:** split small-domain projected bit-vector factors in UniformSampler ([#6980](https://github.com/celox-sim/celox/issues/6980)) ([e140005](https://github.com/celox-sim/celox/commit/e1400050ff9992d5eab0fe8a011d4b51294b8835))

## [0.2.2](https://github.com/celox-sim/celox/compare/aplite-v0.2.1...aplite-v0.2.2) (2026-12-20)


### Bug Fixes

* **aplite:** factor independent masked words before bit blasting ([cc36660](https://github.com/celox-sim/celox/commit/cc366605625bd959f4a3971ddc197d1250b4f962))
* **aplite:** factor independent masked words before bit blasting ([#6611](https://github.com/celox-sim/celox/issues/6611)) ([056cb2f](https://github.com/celox-sim/celox/commit/056cb2f849026a8e6ac0965b23730e081fc65b50))
* **aplite:** propagate forced inputs before building multiplier diagrams ([e73ec9f](https://github.com/celox-sim/celox/commit/e73ec9fe65e351eab6d646ecdf459fc252cebb77))
* **aplite:** propagate forced inputs before building multiplier diagrams ([#6612](https://github.com/celox-sim/celox/issues/6612)) ([945b224](https://github.com/celox-sim/celox/commit/945b224fc353c46d53e327009ce1b990893ecc21))

## [0.2.1](https://github.com/celox-sim/celox/compare/aplite-v0.2.0...aplite-v0.2.1) (2026-12-20)


### Performance Improvements

* **aplite:** certify complete projections by blocking hidden literals ([04329f3](https://github.com/celox-sim/celox/commit/04329f39be100390062afdd05bdb0f01d5ab2273))
* **aplite:** certify complete projections by blocking hidden literals ([#6472](https://github.com/celox-sim/celox/issues/6472)) ([3337410](https://github.com/celox-sim/celox/commit/333741028f4985d55c5832bc8a507f972b54ee95))
* **aplite:** compile linear comparisons from bit-vector carries ([95718c2](https://github.com/celox-sim/celox/commit/95718c23249ae63aa8d2428e812a5ea520ff5e66))
* **aplite:** compile linear comparisons from bit-vector carries ([#6493](https://github.com/celox-sim/celox/issues/6493)) ([35b1192](https://github.com/celox-sim/celox/commit/35b11924a435f5e3ebe6aa7c3570833091986a9e))
* **aplite:** count binary matrices by outstanding column quotas ([49d976b](https://github.com/celox-sim/celox/commit/49d976b210aab31630c56da652f90b022e04afe3))
* **aplite:** count binary matrices by outstanding column quotas ([#6477](https://github.com/celox-sim/celox/issues/6477)) ([75956de](https://github.com/celox-sim/celox/commit/75956de725d5501097b7a57b1809d8e1b0c614e3))
* **aplite:** count distinct words under a shared unsigned bound ([de1bef8](https://github.com/celox-sim/celox/commit/de1bef8667e08c2e7fba567ea7a694f60053d507))
* **aplite:** count distinct words under a shared unsigned bound ([#6462](https://github.com/celox-sim/celox/issues/6462)) ([502c9cb](https://github.com/celox-sim/celox/commit/502c9cb43c059cda7a7619ca43039c36d307340f))
* **aplite:** count longer clauses in sparse separator tables ([83f344f](https://github.com/celox-sim/celox/commit/83f344f34fce93cd51f9036dca8194b6b6c4ee04))
* **aplite:** count longer clauses in sparse separator tables ([#6465](https://github.com/celox-sim/celox/issues/6465)) ([874161b](https://github.com/celox-sim/celox/commit/874161be7b456f059befd5eb48a9af507d2b1590))
* **aplite:** count small visible residuals with word tables ([a0b914d](https://github.com/celox-sim/celox/commit/a0b914de81247bbbe8b34ea2a2f47fb16f35fa55))
* **aplite:** count small visible residuals with word tables ([#6471](https://github.com/celox-sim/celox/issues/6471)) ([f941cc2](https://github.com/celox-sim/celox/commit/f941cc26643a60fbd6b123ecf8a687c72a679dc8))
* **aplite:** detect impossible matchings and quotas before seeded search ([8be6c57](https://github.com/celox-sim/celox/commit/8be6c57a360262624bfa08329072056685dfe386))
* **aplite:** detect impossible matchings and quotas before seeded search ([#6478](https://github.com/celox-sim/celox/issues/6478)) ([92c4ab0](https://github.com/celox-sim/celox/commit/92c4ab088148dc6e9724616b4a9d23b62938c12b))
* **aplite:** probe forced and equivalent bits before counting ([68cac80](https://github.com/celox-sim/celox/commit/68cac80d88adcf86e6db91b5a8be76d3fcf8532b))
* **aplite:** probe forced and equivalent bits before counting ([#6470](https://github.com/celox-sim/celox/issues/6470)) ([6620e68](https://github.com/celox-sim/celox/commit/6620e68366a8db984a8fb77960b21f5ba71e5a85))
* **aplite:** propagate saturated pair limits across credit graphs ([1e1f329](https://github.com/celox-sim/celox/commit/1e1f329307fb6094caf1ba5afa5a31804dc77f61))
* **aplite:** propagate saturated pair limits across credit graphs ([#6487](https://github.com/celox-sim/celox/issues/6487)) ([93e9157](https://github.com/celox-sim/celox/commit/93e91575b8e75feb00060b8a61a84547f8e74241))
* **aplite:** rank constrained matchings with overlapping port domains ([2d8da2b](https://github.com/celox-sim/celox/commit/2d8da2b54e4823c8bc378888b81d20b3aa798f25))
* **aplite:** rank constrained matchings with overlapping port domains ([#6476](https://github.com/celox-sim/celox/issues/6476)) ([05077a4](https://github.com/celox-sim/celox/commit/05077a4dc649d93713cd3d2f857a586a2c8a65b1))
* **aplite:** rank nonwrapping addresses by window offsets ([a77bf41](https://github.com/celox-sim/celox/commit/a77bf411ed3101363b4c9894ef7ed7fbc68a3621))
* **aplite:** rank nonwrapping addresses by window offsets ([#6503](https://github.com/celox-sim/celox/issues/6503)) ([6afdabb](https://github.com/celox-sim/celox/commit/6afdabb31aa6b5bb1c763b4fbdb348064f787253))
* **aplite:** sift live bit-vector diagrams on storage exhaustion ([b20e1a5](https://github.com/celox-sim/celox/commit/b20e1a571950d230a112fb58380f839d0666f8ba))
* **aplite:** sift live bit-vector diagrams on storage exhaustion ([#6492](https://github.com/celox-sim/celox/issues/6492)) ([e66eba8](https://github.com/celox-sim/celox/commit/e66eba8e64b7be4f42aaf14745fadfcfd5808a33))
* **aplite:** solve packed lane equations and parity by elimination ([3a442e5](https://github.com/celox-sim/celox/commit/3a442e5a53487de164199568c061ce793220c2c5))
* **aplite:** solve packed lane equations and parity by elimination ([#6486](https://github.com/celox-sim/celox/issues/6486)) ([485a6d7](https://github.com/celox-sim/celox/commit/485a6d7ee979ddf9f838560cb503cb0e017d5e55))

## [0.2.0](https://github.com/celox-sim/celox/compare/aplite-v0.1.0...aplite-v0.2.0) (2026-12-17)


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


### Bug Fixes

* **release:** update the workspace dependency and lockfile for Aplite ([1cf43ad](https://github.com/celox-sim/celox/commit/1cf43ad322dce6e8e012d70afce44f17fc72fb8b))
* **release:** update the workspace dependency and lockfile for Aplite ([#6093](https://github.com/celox-sim/celox/issues/6093)) ([5ff9846](https://github.com/celox-sim/celox/commit/5ff9846326bb43117ac9d485903d91e1ff211b8d))
* **sv:** preserve iff gates across hierarchy and fork activations ([9f0707b](https://github.com/celox-sim/celox/commit/9f0707bb0845cca82abf3b372aea131e69500560))
* **sv:** resolve non-ANSI port range checks against master ([eaf776b](https://github.com/celox-sim/celox/commit/eaf776bcd7953695934de558c2be5cd6c2548506))


### Performance Improvements

* **aplite:** compact diagram caches and resume Shannon expansions directly ([a14aa8b](https://github.com/celox-sim/celox/commit/a14aa8b65094371c85860ae89458592d83c459a9))
* **aplite:** compact diagram caches and resume Shannon expansions directly ([#5676](https://github.com/celox-sim/celox/issues/5676)) ([c63f1ea](https://github.com/celox-sim/celox/commit/c63f1ea58b8b03816c34304ba10117f14a069f8e))
* **aplite:** count binary clauses with separator tables ([6ea99b4](https://github.com/celox-sim/celox/commit/6ea99b4d81306a9a13f1943a3fa1d7039114aade))
* **aplite:** count binary clauses with separator tables ([#5623](https://github.com/celox-sim/celox/issues/5623)) ([9a1f08a](https://github.com/celox-sim/celox/commit/9a1f08a55a6dc61801499b174ac0b087ad8bd840))
* **aplite:** count Boolean components with up to 1024 inputs ([0f98bed](https://github.com/celox-sim/celox/commit/0f98bedf2c2162908f9ab9a531c30f8999b4a356))
* **aplite:** count Boolean components with up to 1024 inputs ([#5617](https://github.com/celox-sim/celox/issues/5617)) ([442d1f8](https://github.com/celox-sim/celox/commit/442d1f8b7139db9bcccf74334ec9d7147fd9caa3))
* **aplite:** count projected Boolean clauses with cached DPLL ([ec2cee0](https://github.com/celox-sim/celox/commit/ec2cee08ac254cb93762b7954ac1414474cd1c06))
* **aplite:** count projected Boolean clauses with cached DPLL ([#5614](https://github.com/celox-sim/celox/issues/5614)) ([4b8d62b](https://github.com/celox-sim/celox/commit/4b8d62b574b34a441db87b7c61aa87bf81fe8e32))
* **aplite:** count sparse ternary clauses with separator tables ([34c962b](https://github.com/celox-sim/celox/commit/34c962b1c290c73b7e5bb7cabcd1c63dc0eaa560))
* **aplite:** count sparse ternary clauses with separator tables ([#5626](https://github.com/celox-sim/celox/issues/5626)) ([3a8583e](https://github.com/celox-sim/celox/commit/3a8583e181e7f22cb6cf37a5c64e3f3915d0ce1e))
* **aplite:** eliminate dependent words before exact sampling ([18ec679](https://github.com/celox-sim/celox/commit/18ec6798fd50d6956c5f8c04bd4cdf78e4bfa8ec))
* **aplite:** eliminate dependent words before exact sampling ([#5591](https://github.com/celox-sim/celox/issues/5591)) ([c5016e3](https://github.com/celox-sim/celox/commit/c5016e366bdd10b30fa9897f9fe1f13f7da56016))
* **aplite:** eliminate hidden bits with local decision diagrams ([be354da](https://github.com/celox-sim/celox/commit/be354da3f4ca63fba9c8dc89cc9d76811186b0eb))
* **aplite:** eliminate hidden bits with local decision diagrams ([#5632](https://github.com/celox-sim/celox/issues/5632)) ([47fa644](https://github.com/celox-sim/celox/commit/47fa64401e87eac41911242bce4e3d88329a54df))
* **aplite:** enumerate narrow projections beyond 2048 Boolean inputs ([3e792cc](https://github.com/celox-sim/celox/commit/3e792ccda5e8cc8536d14ed7f0e2123b2bb22c4b))
* **aplite:** enumerate narrow projections beyond 2048 Boolean inputs ([#5677](https://github.com/celox-sim/celox/issues/5677)) ([630a8ec](https://github.com/celox-sim/celox/commit/630a8ecd4f0349a18ded20138173182d30c698e3))
* **aplite:** enumerate small projected sets with scoped SAT blockers ([50a8043](https://github.com/celox-sim/celox/commit/50a8043cfe2498ae3069bb2f5c98e9535ce39210))
* **aplite:** enumerate small projected sets with scoped SAT blockers ([#5639](https://github.com/celox-sim/celox/issues/5639)) ([79aa360](https://github.com/celox-sim/celox/commit/79aa360ecfe16cceb75afdbe84a6cc605ccba70b))
* **aplite:** factor independent constraints for exact sampling ([e6c6340](https://github.com/celox-sim/celox/commit/e6c6340d5f3a68f7811567dd72c315f32b7fff8b))
* **aplite:** factor independent constraints for exact sampling ([#5592](https://github.com/celox-sim/celox/issues/5592)) ([3ffcd32](https://github.com/celox-sim/celox/commit/3ffcd3253df20d62db428140812773c02236790b))
* **aplite:** group constraints by index and compare leaves directly ([48e6134](https://github.com/celox-sim/celox/commit/48e6134da2b188778a616e99313832007451e32b))
* **aplite:** group constraints by index and compare leaves directly ([#5665](https://github.com/celox-sim/celox/issues/5665)) ([ebca2b4](https://github.com/celox-sim/celox/commit/ebca2b43ff864b8ca0b54f3d7a61e948ce6cb2ff))
* **aplite:** index factors and prioritize short clauses for projection ([6ec0251](https://github.com/celox-sim/celox/commit/6ec0251c869cae5bfb77fe746ef663fa37842c5e))
* **aplite:** index factors and prioritize short clauses for projection ([#5640](https://github.com/celox-sim/celox/issues/5640)) ([d5239c8](https://github.com/celox-sim/celox/commit/d5239c84bafc87767077907ec963a39f6dd9e4e7))
* **aplite:** narrow separator counts and release intermediate tables ([146a2b8](https://github.com/celox-sim/celox/commit/146a2b8affb7fd02445ec1f3980d745d80ae0ae8))
* **aplite:** narrow separator counts and release intermediate tables ([#5633](https://github.com/celox-sim/celox/issues/5633)) ([e36380b](https://github.com/celox-sim/celox/commit/e36380b67818498498ea08dc0f57c8f165943eb9))
* **aplite:** propagate circuit inputs and sift projected diagrams ([29abaeb](https://github.com/celox-sim/celox/commit/29abaeb46c7debce6fceac9262fcc7c54c3bda0c))
* **aplite:** propagate circuit inputs and sift projected diagrams ([#5642](https://github.com/celox-sim/celox/issues/5642)) ([f521c07](https://github.com/celox-sim/celox/commit/f521c07fdd14ba5e1438b5dbd2de0aabd14be5f8))
* **aplite:** propagate paired implications in projected circuits ([5351fbb](https://github.com/celox-sim/celox/commit/5351fbbd48303265917b155d34ebcc339c6872ce))
* **aplite:** propagate paired implications in projected circuits ([#5666](https://github.com/celox-sim/celox/issues/5666)) ([960a232](https://github.com/celox-sim/celox/commit/960a2325094451db5f6f45c1aeb759f3b240cb69))
* **aplite:** prove full projections with local gate tables ([f8b03fa](https://github.com/celox-sim/celox/commit/f8b03fad8373f3d914bbbda0f222056e45793fa3))
* **aplite:** prove full projections with local gate tables ([#5663](https://github.com/celox-sim/celox/issues/5663)) ([9354ac8](https://github.com/celox-sim/celox/commit/9354ac87f46bfccc8b483610eb97490aa14decb6))
* **aplite:** rank bounded sum intervals across modular wraps ([e2f9cf8](https://github.com/celox-sim/celox/commit/e2f9cf86110552f7c1bf0f041b47a05ff36049c2))
* **aplite:** rank bounded sum intervals across modular wraps ([#5637](https://github.com/celox-sim/celox/issues/5637)) ([1e3a94b](https://github.com/celox-sim/celox/commit/1e3a94b0ddc97d3580e24fad48fea6003eb0f140))
* **aplite:** rank bounded word sums with cumulative counts ([fd505ef](https://github.com/celox-sim/celox/commit/fd505ef4a9af941213145d0d7a393f816280187c))
* **aplite:** rank bounded word sums with cumulative counts ([#5611](https://github.com/celox-sim/celox/issues/5611)) ([b4fca25](https://github.com/celox-sim/celox/commit/b4fca2584118b1b1984e442b49b74c78f76dfbc5))
* **aplite:** rank complete parity encodings with Gaussian elimination ([864b4a3](https://github.com/celox-sim/celox/commit/864b4a3b1cdea2b267308493ccbf799696c17e88))
* **aplite:** rank complete parity encodings with Gaussian elimination ([#5619](https://github.com/celox-sim/celox/issues/5619)) ([b126160](https://github.com/celox-sim/celox/commit/b12616056adf3f95dc8075b60e957f772fe045de))
* **aplite:** rank large Boolean components using local separator indices ([0e82aab](https://github.com/celox-sim/celox/commit/0e82aab9d79d80139d8bbcce0dcae8df3f82d4ad))
* **aplite:** rank large Boolean components using local separator indices ([#5638](https://github.com/celox-sim/celox/issues/5638)) ([1b8cf21](https://github.com/celox-sim/celox/commit/1b8cf21211a1c3e6ba1be8eb5e91b98f3ecec314))
* **aplite:** rank modular products without a decision diagram ([2492602](https://github.com/celox-sim/celox/commit/2492602ff69a03311894e433cee3bc904dc3ef1a))
* **aplite:** rank modular products without a decision diagram ([#5595](https://github.com/celox-sim/celox/issues/5595)) ([ef9d4ab](https://github.com/celox-sim/celox/commit/ef9d4ab877006d4e328bea9f815f53e7509d8911))
* **aplite:** recover Boolean gate definitions for exact sampling ([09d29d9](https://github.com/celox-sim/celox/commit/09d29d914d22aefa114b90a5c44f9fb69bbb2898))
* **aplite:** recover Boolean gate definitions for exact sampling ([#5597](https://github.com/celox-sim/celox/issues/5597)) ([f3211cd](https://github.com/celox-sim/celox/commit/f3211cd413c67f761ad6c6909cc0984a83141766))
* **aplite:** reduce projected CNFs and reconstruct eliminated bits ([58ac10f](https://github.com/celox-sim/celox/commit/58ac10f6599d2799843339254fce11d820d492cd))
* **aplite:** reduce projected CNFs and reconstruct eliminated bits ([#5622](https://github.com/celox-sim/celox/issues/5622)) ([7399f96](https://github.com/celox-sim/celox/commit/7399f960b0e143bd8863bb3aa72cd73e9ce5f42d))
* **aplite:** retain SAT decisions when blocking projected tuples ([87dc8bf](https://github.com/celox-sim/celox/commit/87dc8bf0d0fad340400c447020b859053fb981a6))
* **aplite:** retain SAT decisions when blocking projected tuples ([#5664](https://github.com/celox-sim/celox/issues/5664)) ([2e3715d](https://github.com/celox-sim/celox/commit/2e3715dd2bc1bd81a1c0012cded669b852756675))
* **aplite:** reuse the original Boolean expression across uniform draws ([a17eb40](https://github.com/celox-sim/celox/commit/a17eb4022730110845c45beb49c56952c4459831))
* **aplite:** reuse the original Boolean expression across uniform draws ([#5616](https://github.com/celox-sim/celox/issues/5616)) ([31ba03a](https://github.com/celox-sim/celox/commit/31ba03ae18f0cfb284f5176313afe91ce510ce02))
* **aplite:** sample distinct words with nested exclusions ([b02a757](https://github.com/celox-sim/celox/commit/b02a7576fa724bdea5480d5417f5cf3432d99007))
* **aplite:** sample distinct words with nested exclusions ([#5596](https://github.com/celox-sim/celox/issues/5596)) ([51cff61](https://github.com/celox-sim/celox/commit/51cff61faea10f199a3dc5971a129e91ede307db))
* **aplite:** track candidate pivots by separator degree ([f15f059](https://github.com/celox-sim/celox/commit/f15f05977874542da84775ade92f29190e70f0c2))
* **aplite:** track candidate pivots by separator degree ([#5655](https://github.com/celox-sim/celox/issues/5655)) ([165b1c4](https://github.com/celox-sim/celox/commit/165b1c4e7dbd0c817f3718c7b9828a7ad403eb99))
* **aplite:** try SAT first for tightly constrained projections ([800b9e6](https://github.com/celox-sim/celox/commit/800b9e6554a41391309902836793775d2316acfe))
* **aplite:** try SAT first for tightly constrained projections ([#5656](https://github.com/celox-sim/celox/issues/5656)) ([4f8030f](https://github.com/celox-sim/celox/commit/4f8030f749f0b7fbd051632d4290ddf6fdd40b17))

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
