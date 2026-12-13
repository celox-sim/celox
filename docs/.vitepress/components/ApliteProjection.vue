<script setup lang="ts">
import { computed, ref } from "vue";
import { useData } from "vitepress";

const { lang } = useData();
const ja = computed(() => lang.value === "ja");
const width = ref(3);
const joint = ref(true);
const payloads = computed(() => 2 ** width.value);
const count = computed(() => (joint.value ? payloads.value : 1) + 1);
const probability = computed(() => 100 / count.value);
</script>

<template>
  <section class="projection" :aria-label="ja ? '抽選対象による確率の変化' : 'Projection and probability'">
    <div class="controls">
      <label>
        {{ ja ? "抽選対象" : "Sample uniformly over" }}
        <select v-model="joint">
          <option :value="true">{{ ja ? "gate と data" : "gate and data" }}</option>
          <option :value="false">{{ ja ? "gate のみ" : "gate only" }}</option>
        </select>
      </label>
      <label>
        {{ ja ? "data の幅" : "Data width" }}
        <select v-model="width">
          <option v-for="n in [1, 2, 3, 4, 8, 16]" :key="n" :value="n">
            {{ n }} {{ ja ? "ビット" : n === 1 ? "bit" : "bits" }}
          </option>
        </select>
      </label>
    </div>
    <div class="result" aria-live="polite">
      <div class="summary">
        <span>{{ ja ? "gate が 1 になる確率" : "Probability of gate = 1" }}</span>
        <strong>1 / {{ count }}</strong>
      </div>
      <div class="track" aria-hidden="true">
        <div :style="{ width: probability + '%' }" />
      </div>
      <div class="key">
        <span>gate = 0 {{ (100 - probability).toFixed(3) }}%</span>
        <span>gate = 1 {{ probability.toFixed(3) }}%</span>
      </div>
      <div class="note" v-if="ja">
        gate が 0 のとき、data は {{ payloads }} 通りです。
        {{ joint ? "各組を別々に数えます。" : "どの値も同じ抽選結果として 1 回だけ数えます。" }}
        gate が 1 のとき、data は 0 に決まります。
      </div>
      <div class="note" v-else>
        With gate = 0, data has {{ payloads }} possible values.
        {{ joint ? "Each pair counts separately." : "They all count as one outcome." }}
        With gate = 1, data must be zero.
      </div>
    </div>
  </section>
</template>

<style scoped>
.projection {
  margin: 1.5rem 0;
  padding: 1.2rem;
  border: 1px solid var(--vp-c-divider);
  border-radius: 14px;
  background: var(--vp-c-bg-soft);
  font-size: 14px;
  line-height: 1.6;
}
.controls, .summary, .key {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 0.6rem;
  flex-wrap: wrap;
}
.controls label {
  flex: 1 1 10rem;
  font-weight: 500;
}
select {
  display: block;
  width: 100%;
  margin-top: 0.3rem;
  padding: 0.45rem;
  border: 1px solid var(--vp-c-divider);
  border-radius: 6px;
  color: var(--vp-c-text-1);
  background: var(--vp-c-bg);
  appearance: auto;
  cursor: pointer;
}
select:focus-visible {
  outline: 2px solid var(--vp-c-brand-1);
}
.summary {
  margin-top: 1rem;
  font-weight: 500;
}
.summary strong {
  font-size: 1.45rem;
  font-variant-numeric: tabular-nums;
}
.track {
  overflow: hidden;
  display: flex;
  justify-content: flex-end;
  margin: 0.5rem 0;
  border-radius: 6px;
  height: 16px;
  background: var(--vp-c-brand-2);
}
.track div, .key span:last-child::before {
  background: var(--vp-c-green-2);
}
.key {
  font-variant-numeric: tabular-nums;
  font-size: 13px;
}
.key span::before {
  content: "";
  display: inline-block;
  width: 9px;
  height: 9px;
  margin-right: 0.4rem;
  border-radius: 50%;
  background: var(--vp-c-brand-2);
}
.note {
  margin-top: 0.8rem;
  color: var(--vp-c-text-2);
}
</style>
