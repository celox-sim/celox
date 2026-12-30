const __vite__mapDeps=(i,m=__vite__mapDeps,d=(m.f||(m.f=["assets/freemarker2-Bf3f6YnD.js","assets/editor.api-COc04mSV.js","assets/editor-tbFMNpCN.css","assets/handlebars-CcWNDO6j.js","assets/html-CsOsdYiq.js","assets/javascript-DS8uVmM6.js","assets/typescript-C62TI7GB.js","assets/liquid-ifDS2x9G.js","assets/mdx-C0-QAkH3.js","assets/python-DIyzAYNS.js","assets/razor-8dcufk_L.js","assets/typescript-BmMKbpGz.js","assets/xml-pt25-HDV.js","assets/yaml-BI_CPO5a.js","assets/cssMode-BtQ_v--S.js","assets/workers-D2hql679.js","assets/toggleHighContrast-DFC0ygPt.js","assets/toggleHighContrast-ByPUNj4h.css","assets/lspLanguageFeatures-z6HOyHk9.js","assets/htmlMode-DZJuvCqc.js","assets/jsonMode-6iBB6DJ-.js","assets/celox-wasm-loader-UQbz3Vnw.js","assets/rolldown-runtime-9C0vUP4u.js"])))=>i.map(i=>d[i]);
import{i as e,t}from"./rolldown-runtime-9C0vUP4u.js";import{a as n,n as r,o as i,r as a,s as o,t as s}from"./editor.api-COc04mSV.js";import{t as c}from"./toggleHighContrast-DFC0ygPt.js";import{r as l,t as u}from"./register-B8_fZX0A.js";(function(){let e=document.createElement(`link`).relList;if(e&&e.supports&&e.supports(`modulepreload`))return;for(let e of document.querySelectorAll(`link[rel="modulepreload"]`))t(e);new MutationObserver(e=>{for(let n of e)if(n.type===`childList`)for(let e of n.addedNodes)e.tagName===`LINK`&&e.rel===`modulepreload`&&t(e)}).observe(document,{childList:!0,subtree:!0});function t(e){var t;if(e.ep)return;e.ep=!0;let n=(t={},e.integrity&&(t.integrity=e.integrity),e.referrerPolicy&&(t.referrerPolicy=e.referrerPolicy),t.credentials=e.crossOrigin===`use-credentials`?`include`:e.crossOrigin===`anonymous`?`omit`:`same-origin`,t);fetch(e.href,n)}})();var d=e=>String(e);d.open=d.close=``;var f=()=>d,p=`\x1B[39m`,m=`\x1B[49m`,h=(e,t,n,r,i)=>{let a=``,o=0;do a+=e.substring(o,r)+n,o=r+i,r=e.indexOf(t,o);while(~r);return a+e.substring(o)},g=(e,t,n=e,r=e.length)=>{let i=t.length,a=a=>{let o=a+``,s=o.indexOf(t,r);return~s?e+h(o,t,n,s,i)+t:e+o+t};return a.open=e,a.close=t,a},ee=(e,t)=>g(e,t,e,5),te=e=>{let t=e.charCodeAt(0)===35?e.slice(1):e,n=parseInt(t,16)||0;return t.length<6?`${(n>>8&15)*17};${(n>>4&15)*17};${(n&15)*17}`:`${n>>16&255};${n>>8&255};${n&255}`};function ne(e){let t=e?g:f;return{isColorSupported:e,reset:t(`\x1B[0m`,`\x1B[0m`),bold:t(`\x1B[1m`,`\x1B[22m`,`\x1B[22m\x1B[1m`),dim:t(`\x1B[2m`,`\x1B[22m`,`\x1B[22m\x1B[2m`),italic:t(`\x1B[3m`,`\x1B[23m`),underline:t(`\x1B[4m`,`\x1B[24m`),inverse:t(`\x1B[7m`,`\x1B[27m`),hidden:t(`\x1B[8m`,`\x1B[28m`),strikethrough:t(`\x1B[9m`,`\x1B[29m`),black:t(`\x1B[30m`,p),red:t(`\x1B[31m`,p),green:t(`\x1B[32m`,p),yellow:t(`\x1B[33m`,p),blue:t(`\x1B[34m`,p),magenta:t(`\x1B[35m`,p),cyan:t(`\x1B[36m`,p),white:t(`\x1B[37m`,p),gray:t(`\x1B[90m`,p),bgBlack:t(`\x1B[40m`,m),bgRed:t(`\x1B[41m`,m),bgGreen:t(`\x1B[42m`,m),bgYellow:t(`\x1B[43m`,m),bgBlue:t(`\x1B[44m`,m),bgMagenta:t(`\x1B[45m`,m),bgCyan:t(`\x1B[46m`,m),bgWhite:t(`\x1B[47m`,m),blackBright:t(`\x1B[90m`,p),redBright:t(`\x1B[91m`,p),greenBright:t(`\x1B[92m`,p),yellowBright:t(`\x1B[93m`,p),blueBright:t(`\x1B[94m`,p),magentaBright:t(`\x1B[95m`,p),cyanBright:t(`\x1B[96m`,p),whiteBright:t(`\x1B[97m`,p),bgBlackBright:t(`\x1B[100m`,m),bgRedBright:t(`\x1B[101m`,m),bgGreenBright:t(`\x1B[102m`,m),bgYellowBright:t(`\x1B[103m`,m),bgBlueBright:t(`\x1B[104m`,m),bgMagentaBright:t(`\x1B[105m`,m),bgCyanBright:t(`\x1B[106m`,m),bgWhiteBright:t(`\x1B[107m`,m),rgb:e?(e,t,n)=>ee(`[38;2;${e};${t};${n}m`,p):f,bgRgb:e?(e,t,n)=>ee(`[48;2;${e};${t};${n}m`,m):f,hex:e?e=>ee(`[38;2;${te(e)}m`,p):f,bgHex:e?e=>ee(`[48;2;${te(e)}m`,m):f}}function re(){let e=typeof process<`u`?process:void 0,t=e?.env||{},n=t.FORCE_TTY!==`false`,r=e?.argv||[];return!(`NO_COLOR`in t||r.includes(`--no-color`))&&(`FORCE_COLOR`in t||r.includes(`--color`)||e?.platform===`win32`||n&&t.TERM!==`dumb`||`CI`in t)||typeof window<`u`&&!!window.chrome}var _=function({force:e}={}){return ne(e||re())}();function ie(e,t){return t.forEach(function(t){t&&typeof t!=`string`&&!Array.isArray(t)&&Object.keys(t).forEach(function(n){if(n!=="default"&&!(n in e)){var r=Object.getOwnPropertyDescriptor(t,n);Object.defineProperty(e,n,r.get?r:{enumerable:!0,get:function(){return t[n]}})}})}),Object.freeze(e)}function v(e,t){let n=Object.keys(e),r=t===null?n:n.sort(t);if(Object.getOwnPropertySymbols)for(let t of Object.getOwnPropertySymbols(e))Object.getOwnPropertyDescriptor(e,t).enumerable&&r.push(t);return r}function ae(e,t,n,r,i,a,o=`: `,s){let c=``,l=0,u=e.next();if(!u.done){c+=t.spacingOuter;let d=n+t.indent;for(;!u.done;){if(c+=d,l++===t.maxWidth){c+=typeof s==`number`?`…(${s-l+1})`:`…`;break}let n=a(u.value[0],t,d,r,i),f=a(u.value[1],t,d,r,i);c+=n+o+f,(u=e.next()).done?t.min||(c+=`,`):c+=`,${t.spacingInner}`}c+=t.spacingOuter+n}return c}function oe(e,t,n,r,i,a,o){let s=``,c=0,l=e.next();if(!l.done){s+=t.spacingOuter;let u=n+t.indent;for(;!l.done;){if(s+=u,c++===t.maxWidth){s+=typeof o==`number`?`…(${o-c+1})`:`…`;break}s+=a(l.value,t,u,r,i),(l=e.next()).done?t.min||(s+=`,`):s+=`,${t.spacingInner}`}s+=t.spacingOuter+n}return s}function se(e,t,n,r,i,a){let o=``;e=e instanceof ArrayBuffer?new DataView(e):e;let s=e=>e instanceof DataView,c=s(e)?e.byteLength:e.length;if(c>0){o+=t.spacingOuter;let l=n+t.indent;for(let n=0;n<c;n++){if(o+=l,n===t.maxWidth){o+=`…(${c-n})`;break}(s(e)||n in e)&&(o+=a(s(e)?e.getInt8(n):e[n],t,l,r,i)),n<c-1?o+=`,${t.spacingInner}`:t.min||(o+=`,`)}o+=t.spacingOuter+n}return o}function ce(e,t,n,r,i,a,o=t.compareKeys){let s=``,c=v(e,o);if(c.length>0){s+=t.spacingOuter;let o=n+t.indent;for(let n=0;n<c.length;n++){if(s+=o,n===t.maxWidth){s+=`…(${c.length-n})`;break}let l=c[n],u=!t.quoteKeys&&ue(l)?l:a(l,t,o,r,i),d=a(e[l],t,o,r,i);s+=`${u}: ${d}`,n<c.length-1?s+=`,${t.spacingInner}`:t.min||(s+=`,`)}s+=t.spacingOuter+n}return s}var le=/^[a-z_]\w*$/i;function ue(e){return typeof e==`string`&&e!==`__proto__`&&le.test(e)}var de=typeof Symbol==`function`&&Symbol.for?Symbol.for(`jest.asymmetricMatcher`):1267621,fe=` `,pe={serialize:(e,t,n,r,i,a)=>{let o=e.toString();if(o===`ArrayContaining`||o===`ArrayNotContaining`)return++r>t.maxDepth?`[${o}]`:`${o+fe}[${se(e.sample,t,n,r,i,a)}]`;if(o===`ObjectContaining`||o===`ObjectNotContaining`)return++r>t.maxDepth?`[${o}]`:`${o+fe}{${ce(e.sample,t,n,r,i,a)}}`;if(o===`StringMatching`||o===`StringNotMatching`||o===`StringContaining`||o===`StringNotContaining`)return o+fe+a(e.sample,t,n,r,i);if(typeof e.toAsymmetricMatcher!=`function`)throw TypeError(`Asymmetric matcher ${e.constructor.name} does not implement toAsymmetricMatcher()`);return e.toAsymmetricMatcher().replaceAll(`
`,`
${n}`)},test:e=>e&&e.$$typeof===de},me=` `,he=new Set([`DOMStringMap`,`NamedNodeMap`]),ge=/^(?:HTML\w*Collection|NodeList)$/,_e={serialize:(e,t,n,r,i,a)=>{let o=e.constructor.name;return++r>t.maxDepth?`[${o}]`:(t.min?``:o+me)+(he.has(o)?`{${ce(e.constructor.name===`NamedNodeMap`?[...e].reduce((e,t)=>(e[t.name]=t.value,e),{}):{...e},t,n,r,i,a)}}`:`[${se([...e],t,n,r,i,a)}]`)},test:e=>{var t;return e&&e.constructor&&!!e.constructor.name&&(t=e.constructor.name,he.has(t)||ge.test(t))}};function ve(e){return e.replaceAll(`<`,`&lt;`).replaceAll(`>`,`&gt;`)}function ye(e,t,n,r,i,a,o){let s=r+n.indent,c=n.colors;return e.map(e=>{let l=t[e];if(typeof l==`string`&&l[0]===`_`&&l.startsWith(`__vitest_`)&&/__vitest_\d+__/.test(l))return``;let u=o(l,n,s,i,a);return typeof l!=`string`&&(u.includes(`
`)&&(u=n.spacingOuter+s+u+n.spacingOuter+r),u=`{${u}}`),`${n.spacingInner+r+c.prop.open+e+c.prop.close}=${c.value.open}${u}${c.value.close}`}).join(``)}function be(e,t,n,r,i,a){return e.map(e=>t.spacingOuter+n+(typeof e==`string`?xe(e,t):a(e,t,n,r,i))).join(``)}function xe(e,t){let n=t.colors.content;return n.open+ve(e)+n.close}function Se(e,t,n,r,i){let a=r.colors.tag;return`${a.open}<${e}${t&&a.close+t+r.spacingOuter+i+a.open}${n?`>${a.close}${n}${r.spacingOuter}${i}${a.open}</${e}`:`${t&&!r.min?``:` `}/`}>${a.close}`}function Ce(e,t){let n=t.colors.tag;return`${n.open}<${e}${n.close} …${n.open} />${n.close}`}var we=1,Te=3,Ee=8,et=11,tt=/^(?:(?:HTML|SVG)\w*)?Element$/;function nt(e){let t=e.constructor.name,{nodeType:n,tagName:r}=e,i=typeof r==`string`&&r.includes(`-`)||function(e){try{return typeof e.hasAttribute==`function`&&e.hasAttribute(`is`)}catch{return!1}}(e);return n===we&&(tt.test(t)||i)||n===Te&&t===`Text`||n===Ee&&t===`Comment`||n===et&&t===`DocumentFragment`}var rt=e=>e?.constructor?.name&&nt(e);function it(e){return e.nodeType===et}function at(e,t){let n=e.filter(e=>e.nodeType!==Te||(e.data||``).trim().length>0);return t&&(n=n.filter(t)),n}function ot(e,t,n,r,i,a,o){if(e.nodeType===Te)return xe(e.data,t);if(e.nodeType===Ee)return function(e,t){let n=t.colors.comment;return`${n.open}<!--${ve(e)}-->${n.close}`}(e.data,t);let s=it(e)?`DocumentFragment`:e.tagName.toLowerCase();if(++r>t.maxDepth)return Ce(s,t);let c=Array.prototype.slice.call(e.childNodes||e.children),l=it(e)||!e.shadowRoot?[]:Array.prototype.slice.call(e.shadowRoot.children),u=o?at(c,o):c,d=o?at(l,o):l;return Se(s,ye(it(e)?[]:Array.from(e.attributes,e=>e.name).sort(),it(e)?{}:[...e.attributes].reduce((e,t)=>(e[t.name]=t.value,e),{}),t,n+t.indent,r,i,a),(d.length>0?function(e,t,n,r,i,a){return t.printShadowRoot===!1?``:[`${t.spacingOuter+n}#shadow-root`,be(e,t,n+t.indent,r,i,a)].join(``)}(d,t,n+t.indent,r,i,a):``)+be(u,t,n+t.indent,r,i,a),t,n)}var st={serialize:(e,t,n,r,i,a)=>ot(e,t,n,r,i,a),test:rt},ct=`@@__IMMUTABLE_ITERABLE__@@`,lt=`@@__IMMUTABLE_LIST__@@`,ut=`@@__IMMUTABLE_KEYED__@@`,dt=`@@__IMMUTABLE_MAP__@@`,ft=`@@__IMMUTABLE_ORDERED__@@`,pt=`@@__IMMUTABLE_RECORD__@@`,mt=`@@__IMMUTABLE_SEQ__@@`,ht=`@@__IMMUTABLE_SET__@@`,gt=`@@__IMMUTABLE_STACK__@@`,_t=e=>`Immutable.${e}`,vt=e=>`[${e}]`,yt=` `,bt=`…`;function xt(e){let t=0;return{next(){if(t<e._keys.length){let n=e._keys[t++];return{done:!1,value:[n,e.get(n)]}}return{done:!0,value:void 0}}}}function St(e,t,n,r,i,a){let o=_t(`Seq`);return++r>t.maxDepth?vt(o):e[ut]?`${o+yt}{${e._iter||e._object?ae(e.entries(),t,n,r,i,a):bt}}`:`${o+yt}[${e._iter||e._array||e._collection||e._iterable?oe(e.values(),t,n,r,i,a):bt}]`}function Ct(e,t,n,r,i,a,o){return++r>t.maxDepth?vt(_t(o)):`${_t(o)+yt}[${oe(e.values(),t,n,r,i,a)}]`}var wt={serialize:(e,t,n,r,i,a)=>e[dt]?function(e,t,n,r,i,a,o){return++r>t.maxDepth?vt(_t(o)):`${_t(o)+yt}{${ae(e.entries(),t,n,r,i,a)}}`}(e,t,n,r,i,a,e[ft]?`OrderedMap`:`Map`):e[lt]?Ct(e,t,n,r,i,a,`List`):e[ht]?Ct(e,t,n,r,i,a,e[ft]?`OrderedSet`:`Set`):e[gt]?Ct(e,t,n,r,i,a,`Stack`):e[mt]?St(e,t,n,r,i,a):function(e,t,n,r,i,a){let o=_t(e._name||`Record`);return++r>t.maxDepth?vt(o):`${o+yt}{${ae(xt(e),t,n,r,i,a)}}`}(e,t,n,r,i,a),test:e=>e&&(e[ct]===!0||e[pt]===!0)};function Tt(e){return e&&e.__esModule&&Object.prototype.hasOwnProperty.call(e,`default`)?e.default:e}var Et={exports:{}},y={},en,tn,nn=(tn||(tn=1,Et.exports=function(){if(en)return y;en=1;var e=Symbol.for(`react.transitional.element`),t=Symbol.for(`react.portal`),n=Symbol.for(`react.fragment`),r=Symbol.for(`react.strict_mode`),i=Symbol.for(`react.profiler`),a=Symbol.for(`react.consumer`),o=Symbol.for(`react.context`),s=Symbol.for(`react.forward_ref`),c=Symbol.for(`react.suspense`),l=Symbol.for(`react.suspense_list`),u=Symbol.for(`react.memo`),d=Symbol.for(`react.lazy`),f=Symbol.for(`react.view_transition`),p=Symbol.for(`react.client.reference`);function m(p){if(typeof p==`object`&&p){var m=p.$$typeof;switch(m){case e:switch(p=p.type){case n:case i:case r:case c:case l:case f:return p;default:switch(p&&=p.$$typeof){case o:case s:case d:case u:case a:return p;default:return m}}case t:return m}}}return y.ContextConsumer=a,y.ContextProvider=o,y.Element=e,y.ForwardRef=s,y.Fragment=n,y.Lazy=d,y.Memo=u,y.Portal=t,y.Profiler=i,y.StrictMode=r,y.Suspense=c,y.SuspenseList=l,y.isContextConsumer=function(e){return m(e)===a},y.isContextProvider=function(e){return m(e)===o},y.isElement=function(t){return typeof t==`object`&&!!t&&t.$$typeof===e},y.isForwardRef=function(e){return m(e)===s},y.isFragment=function(e){return m(e)===n},y.isLazy=function(e){return m(e)===d},y.isMemo=function(e){return m(e)===u},y.isPortal=function(e){return m(e)===t},y.isProfiler=function(e){return m(e)===i},y.isStrictMode=function(e){return m(e)===r},y.isSuspense=function(e){return m(e)===c},y.isSuspenseList=function(e){return m(e)===l},y.isValidElementType=function(e){return!!(typeof e==`string`||typeof e==`function`||e===n||e===i||e===r||e===c||e===l||e===f||typeof e==`object`&&e&&(e.$$typeof===d||e.$$typeof===u||e.$$typeof===o||e.$$typeof===a||e.$$typeof===s||e.$$typeof===p||e.getModuleId!==void 0))},y.typeOf=m,y}()),Et.exports),rn=ie({__proto__:null,default:Tt(nn)},[nn]),an={exports:{}},b={},on,sn,cn=(sn||(sn=1,an.exports=function(){if(on)return b;on=1;var e=Symbol.for(`react.element`),t=Symbol.for(`react.portal`),n=Symbol.for(`react.fragment`),r=Symbol.for(`react.strict_mode`),i=Symbol.for(`react.profiler`),a=Symbol.for(`react.provider`),o=Symbol.for(`react.context`),s=Symbol.for(`react.server_context`),c=Symbol.for(`react.forward_ref`),l=Symbol.for(`react.suspense`),u=Symbol.for(`react.suspense_list`),d=Symbol.for(`react.memo`),f=Symbol.for(`react.lazy`),p=Symbol.for(`react.offscreen`),m=Symbol.for(`react.module.reference`);function h(p){if(typeof p==`object`&&p){var m=p.$$typeof;switch(m){case e:switch(p=p.type){case n:case i:case r:case l:case u:return p;default:switch(p&&=p.$$typeof){case s:case o:case c:case f:case d:case a:return p;default:return m}}case t:return m}}}return b.ContextConsumer=o,b.ContextProvider=a,b.Element=e,b.ForwardRef=c,b.Fragment=n,b.Lazy=f,b.Memo=d,b.Portal=t,b.Profiler=i,b.StrictMode=r,b.Suspense=l,b.SuspenseList=u,b.isAsyncMode=function(){return!1},b.isConcurrentMode=function(){return!1},b.isContextConsumer=function(e){return h(e)===o},b.isContextProvider=function(e){return h(e)===a},b.isElement=function(t){return typeof t==`object`&&!!t&&t.$$typeof===e},b.isForwardRef=function(e){return h(e)===c},b.isFragment=function(e){return h(e)===n},b.isLazy=function(e){return h(e)===f},b.isMemo=function(e){return h(e)===d},b.isPortal=function(e){return h(e)===t},b.isProfiler=function(e){return h(e)===i},b.isStrictMode=function(e){return h(e)===r},b.isSuspense=function(e){return h(e)===l},b.isSuspenseList=function(e){return h(e)===u},b.isValidElementType=function(e){return!!(typeof e==`string`||typeof e==`function`||e===n||e===i||e===r||e===l||e===u||e===p||typeof e==`object`&&e&&(e.$$typeof===f||e.$$typeof===d||e.$$typeof===a||e.$$typeof===o||e.$$typeof===c||e.$$typeof===m||e.getModuleId!==void 0))},b.typeOf=h,b}()),an.exports),ln=ie({__proto__:null,default:Tt(cn)},[cn]),un=Object.fromEntries([`isAsyncMode`,`isConcurrentMode`,`isContextConsumer`,`isContextProvider`,`isElement`,`isForwardRef`,`isFragment`,`isLazy`,`isMemo`,`isPortal`,`isProfiler`,`isStrictMode`,`isSuspense`,`isSuspenseList`,`isValidElementType`].map(e=>[e,t=>ln[e](t)||rn[e](t)]));function dn(e,t=[]){if(Array.isArray(e))for(let n of e)dn(n,t);else e!=null&&e!==!1&&e!==``&&t.push(e);return t}function fn(e){let t=e.type;if(typeof t==`string`)return t;if(typeof t==`function`)return t.displayName||t.name||`Unknown`;if(un.isFragment(e))return`React.Fragment`;if(un.isSuspense(e))return`React.Suspense`;if(typeof t==`object`&&t){if(un.isContextProvider(e))return`Context.Provider`;if(un.isContextConsumer(e))return`Context.Consumer`;if(un.isForwardRef(e)){if(t.displayName)return t.displayName;let e=t.render.displayName||t.render.name||``;return e===``?`ForwardRef`:`ForwardRef(${e})`}if(un.isMemo(e)){let e=t.displayName||t.type.displayName||t.type.name||``;return e===``?`Memo`:`Memo(${e})`}}return`UNDEFINED`}var pn={serialize:(e,t,n,r,i,a)=>++r>t.maxDepth?Ce(fn(e),t):Se(fn(e),ye(function(e){let{props:t}=e;return Object.keys(t).filter(e=>e!==`children`&&t[e]!==void 0).sort()}(e),e.props,t,n+t.indent,r,i,a),be(dn(e.props.children),t,n+t.indent,r,i,a),t,n),test:e=>e!=null&&un.isElement(e)},mn=typeof Symbol==`function`&&Symbol.for?Symbol.for(`react.test.json`):0xea71357,hn={serialize:(e,t,n,r,i,a)=>++r>t.maxDepth?Ce(e.type,t):Se(e.type,e.props?ye(function(e){let{props:t}=e;return t?Object.keys(t).filter(e=>t[e]!==void 0).sort():[]}(e),e.props,t,n+t.indent,r,i,a):``,e.children?be(e.children,t,n+t.indent,r,i,a):``,t,n),test:e=>e&&e.$$typeof===mn},gn=Object.prototype.toString,_n=Date.prototype.toISOString,vn=Error.prototype.toString,yn=RegExp.prototype.toString;function bn(e){return typeof e.constructor==`function`&&e.constructor.name||`Object`}var xn=/^Symbol\((.*)\)(.*)$/,Sn=/\n/g,Cn=class extends Error{constructor(e,t){super(e),this.stack=t,this.name=this.constructor.name}};function wn(e){return e===`[object Array]`||e===`[object ArrayBuffer]`||e===`[object DataView]`||e===`[object Float32Array]`||e===`[object Float64Array]`||e===`[object Int8Array]`||e===`[object Int16Array]`||e===`[object Int32Array]`||e===`[object Uint8Array]`||e===`[object Uint8ClampedArray]`||e===`[object Uint16Array]`||e===`[object Uint32Array]`}function Tn(e,t){return t?`[Function ${e.name||`anonymous`}]`:`[Function]`}function En(e){return Symbol.prototype.toString.call(e).replace(xn,`Symbol($1)`)}function er(e){return`[${vn.call(e)}]`}function tr(e,t,n,r,i){if(e===!0||e===!1)return`${e}`;if(e===void 0)return`undefined`;if(e===null)return`null`;let a=typeof e;if(a===`number`)return Object.is(e,-0)?`-0`:String(e);if(a===`bigint`)return function(e){return String(`${e}n`)}(e);if(a===`string`){let t=i?`'`:`"`;if(r){let n=i?/['\\]/g:/["\\]/g;return`${t}${e.replaceAll(n,`\\$&`)}${t}`}return`${t}${e}${t}`}if(a===`function`)return Tn(e,t);if(a===`symbol`)return En(e);let o=gn.call(e);return o===`[object WeakMap]`?`WeakMap {}`:o===`[object WeakSet]`?`WeakSet {}`:o===`[object Function]`||o===`[object GeneratorFunction]`?Tn(e,t):o===`[object Symbol]`?En(e):o===`[object Date]`?Number.isNaN(+e)?`Date { NaN }`:_n.call(e):o===`[object Error]`?er(e):o===`[object RegExp]`?n?yn.call(e).replaceAll(/[$()*+.?[\\\]^{|}]/g,`\\$&`):yn.call(e):e instanceof Error?er(e):null}function nr(e,t,n,r,i,a){if(i.includes(e))return`[Circular]`;(i=[...i]).push(e);let o=++r>t.maxDepth,s=t.min;if(t.callToJSON&&!o&&e.toJSON&&typeof e.toJSON==`function`&&!a)return sr(e.toJSON(),t,n,r,i,!0);let c=gn.call(e);return c===`[object Arguments]`?o?`[Arguments]`:`${s?``:`Arguments `}[${se(e,t,n,r,i,sr)}]`:wn(c)?o?`[${e.constructor.name}]`:`${!t.printBasicPrototype&&e.constructor.name===`Array`?``:`${e.constructor.name} `}[${se(e,t,n,r,i,sr)}]`:c===`[object Map]`?o?`[Map]`:`Map {${ae(e.entries(),t,n,r,i,sr,` => `,e.size)}}`:c===`[object Set]`?o?`[Set]`:`Set {${oe(e.values(),t,n,r,i,sr,e.size)}}`:o||function(e){return typeof window<`u`&&e===window}(e)?`[${bn(e)}]`:`${!t.printBasicPrototype&&bn(e)===`Object`?``:`${bn(e)} `}{${ce(e,t,n,r,i,sr)}}`}var rr={test:e=>e&&e instanceof Error,serialize(e,t,n,r,i,a){if(i.includes(e))return`[Circular]`;i=[...i,e];let o=++r>t.maxDepth,{message:s,cause:c,...l}=e,u={message:s,...c===void 0?{}:{cause:c},...e instanceof AggregateError?{errors:e.errors}:{},...l},d=e.name===`Error`?bn(e):e.name;return o?`[${d}]`:`${d} {${ce(u,t,n,r,i,a,null)}}`}};function ir(e){return e.serialize!=null}function ar(e,t,n,r,i,a){let o;try{o=ir(e)?e.serialize(t,n,r,i,a,sr):e.print(t,e=>sr(e,n,r,i,a),e=>{let t=r+n.indent;return t+e.replaceAll(Sn,`
${t}`)},{edgeSpacing:n.spacingOuter,min:n.min,spacing:n.spacingInner},n.colors)}catch(e){throw new Cn(e.message,e.stack)}if(typeof o!=`string`)throw TypeError(`pretty-format: Plugin must return type "string" but instead returned "${typeof o}".`);return o}function or(e,t){for(let n of e)try{if(n.test(t))return n}catch(e){throw new Cn(e.message,e.stack)}return null}function sr(e,t,n,r,i,a){let o,s=or(t.plugins,e);if(s!==null)o=ar(s,e,t,n,r,i);else{let s=tr(e,t.printFunctionName,t.escapeRegex,t.escapeString,t.singleQuote);o=s===null?nr(e,t,n,r,i,a):s}return t._outputLengthPerDepth[r]??=0,t._outputLengthPerDepth[r]+=o.length,t._outputLengthPerDepth[r]>t.maxOutputLength&&(t.maxDepth=0),o}var cr={comment:`gray`,content:`reset`,prop:`yellow`,tag:`cyan`,value:`green`},lr=Object.keys(cr),ur={callToJSON:!0,compareKeys:void 0,escapeRegex:!1,escapeString:!0,highlight:!1,indent:2,maxDepth:1/0,maxOutputLength:1e6,maxWidth:1/0,min:!1,plugins:[],printBasicPrototype:!0,printFunctionName:!0,printShadowRoot:!0,theme:cr,singleQuote:!1,quoteKeys:!0,spacingInner:`
`,spacingOuter:`
`};function dr(e){for(let t of Object.keys(e))if(!Object.hasOwn(ur,t))throw Error(`pretty-format: Unknown option "${t}".`);if(e.min&&e.indent!==void 0&&e.indent!==0)throw Error(`pretty-format: Options "min" and "indent" cannot be used together.`)}function fr(){return lr.reduce((e,t)=>{let n=cr[t],r=n&&_[n];if(r&&typeof r.close==`string`&&typeof r.open==`string`)e[t]=r;else throw Error(`pretty-format: Option "theme" has a key "${t}" whose value "${n}" is undefined in ansi-styles.`);return e},Object.create(null))}function pr(e){return{callToJSON:e?.callToJSON??ur.callToJSON,colors:e?.highlight?fr():lr.reduce((e,t)=>(e[t]={close:``,open:``},e),Object.create(null)),compareKeys:typeof e?.compareKeys==`function`||e?.compareKeys===null?e.compareKeys:ur.compareKeys,escapeRegex:function(e){return e?.escapeRegex??ur.escapeRegex}(e),escapeString:function(e){return e?.escapeString??ur.escapeString}(e),indent:e?.min?``:function(e){return Array.from({length:e+1}).join(` `)}(e?.indent??ur.indent),maxDepth:e?.maxDepth??ur.maxDepth,maxWidth:e?.maxWidth??ur.maxWidth,min:e?.min??ur.min,plugins:e?.plugins??ur.plugins,printBasicPrototype:e?.printBasicPrototype??!e?.min,printFunctionName:function(e){return e?.printFunctionName??ur.printFunctionName}(e),printShadowRoot:e?.printShadowRoot??!0,spacingInner:e?.spacingInner??(e?.min?` `:`
`),spacingOuter:e?.spacingOuter??(e?.min?``:`
`),singleQuote:e?.singleQuote??ur.singleQuote,quoteKeys:e?.quoteKeys??ur.quoteKeys,maxOutputLength:e?.maxOutputLength??ur.maxOutputLength,_outputLengthPerDepth:[]}}function mr(e,t){t&&dr(t);let n=pr(t),r=or(n.plugins,e);if(r!==null)return ar(r,e,n,``,0,[]);let i=tr(e,n.printFunctionName,n.escapeRegex,n.escapeString,n.singleQuote);return i===null?nr(e,n,``,0,[]):i}var hr={AsymmetricMatcher:pe,DOMCollection:_e,DOMElement:st,Immutable:wt,ReactElement:pn,ReactTestComponent:hn,Error:rr},{AsymmetricMatcher:gr,DOMCollection:_r,DOMElement:vr,Immutable:yr,ReactElement:br,ReactTestComponent:xr}=hr,Sr=[xr,br,vr,_r,yr,gr];function Cr(e,t=10,{maxLength:n,filterNode:r,...i}={}){let a=n??1e4,o,s=typeof r==`string`?wr(r):r,c=s?[xr,br,function(e){return{test:rt,serialize:(t,n,r,i,a,o)=>ot(t,n,r,i,a,o,e)}}(s),_r,yr,gr]:Sr;try{o=mr(e,{maxDepth:t,escapeString:!1,plugins:c,...i})}catch{o=mr(e,{callToJSON:!1,maxDepth:t,escapeString:!1,plugins:c,...i})}return o.length>=a&&t>1?Cr(e,Math.floor(Math.min(t,2**53-1)/2),{maxLength:n,filterNode:r,...i}):o}function wr(e){return t=>{if(t.nodeType===8)return!1;if(t.nodeType===1&&t.matches)try{return!t.matches(e)}catch{}return!0}}function Tr(e,t){let{truncate:n,multiline:r,...i}=t??{},a={singleQuote:!0,quoteKeys:!1,min:!0,spacingInner:` `,spacingOuter:` `,printBasicPrototype:!1,compareKeys:null,...r?{min:!1,spacingInner:void 0,spacingOuter:void 0}:{}},o=n??0,s=Cr(e,void 0,{...a,...i,maxLength:o||void 0});if(o===0||s.length<=o)return s;let c=Object.prototype.toString.call(e);if(typeof e==`string`){let e=o-1;return e>0&&function(e){return e>=`\ud800`&&e<=`\udbff`}(s[e-1])&&--e,`'${s.slice(1,e)}…'`}return c===`[object Array]`||c===`[object Object]`||c===`[object Set]`||c===`[object Map]`?function(e,t,n){function r(t){return Cr(e,void 0,{...n,maxWidth:t})}return r(Er(0,t,e=>r(e).length<=t))}(e,o,{...a,...i,maxDepth:1}):Cr(e,void 0,{...a,...i,maxDepth:0})}function Er(e,t,n){for(;e+1<t;){let r=Math.floor((e+t)/2);n(r)?e=r:t=r}return e}function ei(e,t,n){let r=typeof e;if(!n.includes(r))throw TypeError(`${t} value must be ${n.join(` or `)}, received "${r}"`)}function ti(e){return typeof e==`object`&&!!e&&!Array.isArray(e)}function ni(e){return Object.prototype.toString.apply(e).slice(8,-1)}function ri(e){let t=new Set;return e===Object.prototype||e===Function.prototype||e===RegExp.prototype?[]:(function(e,t){let n=typeof t==`function`?t:e=>t.add(e);Object.getOwnPropertyNames(e).forEach(n),Object.getOwnPropertySymbols(e).forEach(n)}(e,t),Array.from(t))}var ii={forceWritable:!1};function ai(e,t=ii){return oi(e,new WeakMap,t)}function oi(e,t,n=ii){let r,i;if(t.has(e))return t.get(e);if(Array.isArray(e)){for(i=Array.from({length:r=e.length}),t.set(e,i);r--;)i[r]=oi(e[r],t,n);return i}if(Object.prototype.toString.call(e)===`[object Object]`){i=Object.create(Object.getPrototypeOf(e)),t.set(e,i);let r=ri(e);for(let a of r){let r=Object.getOwnPropertyDescriptor(e,a);if(!r)continue;let o=oi(e[a],t,n);n.forceWritable?Object.defineProperty(i,a,{enumerable:r.enumerable,configurable:!0,writable:!0,value:o}):`get`in r?Object.defineProperty(i,a,{...r,get(){return o}}):Object.defineProperty(i,a,{...r,value:o})}return i}return e}function si(){}function ci(e){let t=e%10,n=e%100;return t===1&&n!==11?`${e}st`:t===2&&n!==12?`${e}nd`:t===3&&n!==13?`${e}rd`:`${e}th`}var li=class{0;1;constructor(e,t){this[0]=e,this[1]=t}};function ui(e,t){if(!e||!t||e.charAt(0)!==t.charAt(0))return 0;let n=0,r=Math.min(e.length,t.length),i=r,a=0;for(;n<i;)e.substring(a,i)===t.substring(a,i)?a=n=i:r=i,i=Math.floor((r-n)/2+n);return i}function di(e,t){if(!e||!t||e.charAt(e.length-1)!==t.charAt(t.length-1))return 0;let n=0,r=Math.min(e.length,t.length),i=r,a=0;for(;n<i;)e.substring(e.length-i,e.length-a)===t.substring(t.length-i,t.length-a)?a=n=i:r=i,i=Math.floor((r-n)/2+n);return i}function fi(e,t){let n=e.length,r=t.length;if(n===0||r===0)return 0;n>r?e=e.substring(n-r):n<r&&(t=t.substring(0,n));let i=Math.min(n,r);if(e===t)return i;let a=0,o=1;for(;;){let n=e.substring(i-o),r=t.indexOf(n);if(r===-1)return a;o+=r,(r===0||e.substring(i-o)===t.substring(0,o))&&(a=o,o++)}}function pi(e){let t=!1,n=[],r=0,i=null,a=0,o=0,s=0,c=0,l=0;for(;a<e.length;)e[a][0]===0?(n[r++]=a,o=c,s=l,l=c=0,i=e[a][1]):(e[a][0]===1?c+=e[a][1].length:l+=e[a][1].length,i&&i.length<=Math.max(o,s)&&i.length<=Math.max(c,l)&&(e.splice(n[r-1],0,new li(-1,i)),e[n[r-1]+1][0]=1,r--,r--,a=r>0?n[r-1]:-1,l=c=s=o=0,i=null,t=!0)),a++;for(t&&bi(e),yi(e),a=1;a<e.length;){if(e[a-1][0]===-1&&e[a][0]===1){let t=e[a-1][1],n=e[a][1],r=fi(t,n),i=fi(n,t);r>=i?(r>=t.length/2||r>=n.length/2)&&(e.splice(a,0,new li(0,n.substring(0,r))),e[a-1][1]=t.substring(0,t.length-r),e[a+1][1]=n.substring(r),a++):(i>=t.length/2||i>=n.length/2)&&(e.splice(a,0,new li(0,t.substring(0,i))),e[a-1][0]=1,e[a-1][1]=n.substring(0,n.length-i),e[a+1][0]=-1,e[a+1][1]=t.substring(i),a++),a++}a++}}var mi=/[^a-z0-9]/i,hi=/\s/,gi=/[\r\n]/,_i=/\n\r?\n$/,vi=/^\r?\n\r?\n/;function yi(e){let t=1;for(;t<e.length-1;){if(e[t-1][0]===0&&e[t+1][0]===0){let n=e[t-1][1],r=e[t][1],i=e[t+1][1],a=di(n,r);if(a){let e=r.substring(r.length-a);n=n.substring(0,n.length-a),r=e+r.substring(0,r.length-a),i=e+i}let o=n,s=r,c=i,l=xi(n,r)+xi(r,i);for(;r.charAt(0)===i.charAt(0);){n+=r.charAt(0),r=r.substring(1)+i.charAt(0),i=i.substring(1);let e=xi(n,r)+xi(r,i);e>=l&&(l=e,o=n,s=r,c=i)}e[t-1][1]!==o&&(o?e[t-1][1]=o:(e.splice(t-1,1),t--),e[t][1]=s,c?e[t+1][1]=c:(e.splice(t+1,1),t--))}t++}}function bi(e){e.push(new li(0,``));let t=0,n=0,r=0,i=``,a=``,o;for(;t<e.length;)switch(e[t][0]){case 1:r++,a+=e[t][1],t++;break;case-1:n++,i+=e[t][1],t++;break;case 0:n+r>1?(n!==0&&r!==0&&((o=ui(a,i))!==0&&(t-n-r>0&&e[t-n-r-1][0]===0?e[t-n-r-1][1]+=a.substring(0,o):(e.splice(0,0,new li(0,a.substring(0,o))),t++),a=a.substring(o),i=i.substring(o)),(o=di(a,i))!==0&&(e[t][1]=a.substring(a.length-o)+e[t][1],a=a.substring(0,a.length-o),i=i.substring(0,i.length-o))),t-=n+r,e.splice(t,n+r),i.length&&(e.splice(t,0,new li(-1,i)),t++),a.length&&(e.splice(t,0,new li(1,a)),t++),t++):t!==0&&e[t-1][0]===0?(e[t-1][1]+=e[t][1],e.splice(t,1)):t++,n=r=0,a=i=``}e.at(-1)?.[1]===``&&e.pop();let s=!1;for(t=1;t<e.length-1;)e[t-1][0]===0&&e[t+1][0]===0&&(e[t][1].substring(e[t][1].length-e[t-1][1].length)===e[t-1][1]?(e[t][1]=e[t-1][1]+e[t][1].substring(0,e[t][1].length-e[t-1][1].length),e[t+1][1]=e[t-1][1]+e[t+1][1],e.splice(t-1,1),s=!0):e[t][1].substring(0,e[t+1][1].length)===e[t+1][1]&&(e[t-1][1]+=e[t+1][1],e[t][1]=e[t][1].substring(e[t+1][1].length)+e[t+1][1],e.splice(t+1,1),s=!0)),t++;s&&bi(e)}function xi(e,t){if(!e||!t)return 6;let n=e.charAt(e.length-1),r=t.charAt(0),i=n.match(mi),a=r.match(mi),o=i&&n.match(hi),s=a&&r.match(hi),c=o&&n.match(gi),l=s&&r.match(gi),u=c&&e.match(_i),d=l&&t.match(vi);return u||d?5:c||l?4:i&&!o&&s?3:o||s?2:i||a?1:0}var Si=`Compared values have no visual difference.`,Ci="Compared values serialize to the same structure.\nPrinting internal object structure without calling `toJSON` instead.",wi={},Ti,Ei=function(e){return e&&e.__esModule&&Object.prototype.hasOwnProperty.call(e,`default`)?e.default:e}(function(){if(Ti)return wi;Ti=1,Object.defineProperty(wi,"__esModule",{value:!0}),wi.default=function(e,r,i,a){l(`aLength`,e),l(`bLength`,r),u(`isCommon`,i),u(`foundSubsequence`,a);let o=t(0,e,0,r,i);if(o!==0&&a(o,0,0),e!==o||r!==o){let t=o,s=o,l=n(t,e-1,s,r-1,i),u=e-l,d=r-l,f=o+l;e!==f&&r!==f&&c(0,t,u,s,d,!1,[{foundSubsequence:a,isCommon:i}],[0],[0],{aCommonFollowing:0,aCommonPreceding:0,aEndPreceding:0,aStartFollowing:0,bCommonFollowing:0,bCommonPreceding:0,bEndPreceding:0,bStartFollowing:0,nChangeFollowing:0,nChangePreceding:0,nCommonFollowing:0,nCommonPreceding:0}),l!==0&&a(l,u,d)}};let e=`diff-sequences`,t=(e,t,n,r,i)=>{let a=0;for(;e<t&&n<r&&i(e,n);)e+=1,n+=1,a+=1;return a},n=(e,t,n,r,i)=>{let a=0;for(;e<=t&&n<=r&&i(t,r);)--t,--r,a+=1;return a},r=(e,n,r,i,a,o,s)=>{let c=0,l=-e,u=o[c],d=u;o[c]+=t(u+1,n,i+u-l+1,r,a);let f=e<s?e:s;for(c+=1,l+=2;c<=f;c+=1,l+=2){if(c!==e&&d<o[c])u=o[c];else if(u=d+1,n<=u)return c-1;d=o[c],o[c]=u+t(u+1,n,i+u-l+1,r,a)}return s},i=(e,t,r,i,a,o,s)=>{let c=0,l=e,u=o[c],d=u;o[c]-=n(t,u-1,r,i+u-l-1,a);let f=e<s?e:s;for(c+=1,l-=2;c<=f;c+=1,l-=2){if(c!==e&&o[c]<d)u=o[c];else if((u=d-1)<t)return c-1;d=o[c],o[c]=u-n(t,u-1,r,i+u-l-1,a)}return s},a=(e,r,i,a,o,s,c,l,u,d,f)=>{let p=a-r,m=i-r,h=o-a-m,g=-h-(e-1),ee=-h+(e-1),te=0,ne=e<l?e:l;for(let l=0,m=-e;l<=ne;l+=1,m+=2){let ne=l===0||l!==e&&te<c[l],re=ne?c[l]:te,_=ne?re:re+1,ie=p+_-m,v=t(_+1,i,ie+1,o,s),ae=_+v;if(te=c[l],c[l]=ae,g<=m&&m<=ee){let t=(e-1-(m+h))/2;if(t<=d&&u[t]-1<=ae){let t=p+re-(ne?m+1:m-1),c=n(r,re,a,t,s),l=re-c,u=t-c,d=l+1,h=u+1;f.nChangePreceding=e-1,e-1===d+h-r-a?(f.aEndPreceding=r,f.bEndPreceding=a):(f.aEndPreceding=d,f.bEndPreceding=h),f.nCommonPreceding=c,c!==0&&(f.aCommonPreceding=d,f.bCommonPreceding=h),f.nCommonFollowing=v,v!==0&&(f.aCommonFollowing=_+1,f.bCommonFollowing=ie+1);let g=ae+1,ee=ie+v+1;return f.nChangeFollowing=e-1,e-1===i+o-g-ee?(f.aStartFollowing=i,f.bStartFollowing=o):(f.aStartFollowing=g,f.bStartFollowing=ee),!0}}}return!1},o=(e,r,i,a,o,s,c,l,u,d,f)=>{let p=o-i,m=i-r,h=o-a-m,g=h-e,ee=h+e,te=0,ne=e<d?e:d;for(let d=0,m=e;d<=ne;d+=1,m-=2){let ne=d===0||d!==e&&u[d]<te,re=ne?u[d]:te,_=ne?re:re-1,ie=p+_-m,v=n(r,_-1,a,ie-1,s),ae=_-v;if(te=u[d],u[d]=ae,g<=m&&m<=ee){let n=(e+(m-h))/2;if(n<=l&&ae-1<=c[n]){let n=ie-v;if(f.nChangePreceding=e,e===ae+n-r-a?(f.aEndPreceding=r,f.bEndPreceding=a):(f.aEndPreceding=ae,f.bEndPreceding=n),f.nCommonPreceding=v,v!==0&&(f.aCommonPreceding=ae,f.bCommonPreceding=n),f.nChangeFollowing=e-1,e===1)f.nCommonFollowing=0,f.aStartFollowing=i,f.bStartFollowing=o;else{let n=p+re-(ne?m-1:m+1),r=t(re,i,n,o,s);f.nCommonFollowing=r,r!==0&&(f.aCommonFollowing=re,f.bCommonFollowing=n);let a=re+r,c=n+r;e-1===i+o-a-c?(f.aStartFollowing=i,f.bStartFollowing=o):(f.aStartFollowing=a,f.bStartFollowing=c)}return!0}}}return!1},s=(t,n,s,c,l,u,d,f,p)=>{let m=c-n,h=l-s,g=s-n,ee=l-c,te=ee-g,ne=g,re=g;if(d[0]=n-1,f[0]=s,te%2==0){let e=(t||te)/2,a=(g+ee)/2;for(let t=1;t<=a;t+=1)if(ne=r(t,s,l,m,u,d,ne),t<e)re=i(t,n,c,h,u,f,re);else if(o(t,n,s,c,l,u,d,ne,f,re,p))return}else{let e=((t||te)+1)/2,o=(g+ee+1)/2,_=1;for(ne=r(_,s,l,m,u,d,ne),_+=1;_<=o;_+=1)if(re=i(_-1,n,c,h,u,f,re),_<e)ne=r(_,s,l,m,u,d,ne);else if(a(_,n,s,c,l,u,d,ne,f,re,p))return}throw Error(`${e}: no overlap aStart=${n} aEnd=${s} bStart=${c} bEnd=${l}`)},c=(e,t,n,r,i,a,o,l,u,d)=>{if(i-r<n-t){if((a=!a)&&o.length===1){let{foundSubsequence:e,isCommon:t}=o[0];o[1]={foundSubsequence:(t,n,r)=>{e(t,r,n)},isCommon:(e,n)=>t(n,e)}}let e=t,s=n;t=r,n=i,r=e,i=s}let{foundSubsequence:f,isCommon:p}=o[+!!a];s(e,t,n,r,i,p,l,u,d);let{nChangePreceding:m,aEndPreceding:h,bEndPreceding:g,nCommonPreceding:ee,aCommonPreceding:te,bCommonPreceding:ne,nCommonFollowing:re,aCommonFollowing:_,bCommonFollowing:ie,nChangeFollowing:v,aStartFollowing:ae,bStartFollowing:oe}=d;t<h&&r<g&&c(m,t,h,r,g,a,o,l,u,d),ee!==0&&f(ee,te,ne),re!==0&&f(re,_,ie),ae<n&&oe<i&&c(v,ae,n,oe,i,a,o,l,u,d)},l=(t,n)=>{if(typeof n!=`number`)throw TypeError(`${e}: ${t} typeof ${typeof n} is not a number`);if(!Number.isSafeInteger(n))throw RangeError(`${e}: ${t} value ${n} is not a safe integer`);if(n<0)throw RangeError(`${e}: ${t} value ${n} is a negative integer`)},u=(t,n)=>{let r=typeof n;if(r!==`function`)throw TypeError(`${e}: ${t} typeof ${r} is not a function`)};return wi}());function ea(e,t,n,r,i,a){return e.length===0?r===` `?t&&a.length!==0?n(`${r} ${a}`):``:n(r):n(`${r} ${function(e,t){return e.replace(/\s+$/,e=>t(e))}(e,i)}`)}function ta(e,t,{aColor:n,aIndicator:r,changeLineTrailingSpaceColor:i,emptyFirstOrLastLinePlaceholder:a}){return ea(e,t,n,r,i,a)}function na(e,t,{bColor:n,bIndicator:r,changeLineTrailingSpaceColor:i,emptyFirstOrLastLinePlaceholder:a}){return ea(e,t,n,r,i,a)}function ra(e,t,{commonColor:n,commonIndicator:r,commonLineTrailingSpaceColor:i,emptyFirstOrLastLinePlaceholder:a}){return ea(e,t,n,r,i,a)}function ia(e,t,n,r,{patchColor:i}){return i(`@@ -${e+1},${t-e} +${n+1},${r-n} @@`)}function aa(e,t){let n=e.length,r=t.contextLines,i=r+r,a=n,o=!1,s=0,c=0;for(;c!==n;){let t=c;for(;c!==n&&e[c][0]===0;)c+=1;if(t!==c){if(t===0)c>r&&(a-=c-r,o=!0);else if(c===n){let e=c-t;e>r&&(a-=e-r,o=!0)}else{let e=c-t;e>i&&(a-=e-i,s+=1)}}for(;c!==n&&e[c][0]!==0;)c+=1}let l=s!==0||o;s===0?o&&(a+=1):a+=s+1;let u=a-1,d=[],f=0;l&&d.push(``);let p=0,m=0,h=0,g=0,ee=e=>{let n=d.length;d.push(ra(e,n===0||n===u,t)),h+=1,g+=1},te=e=>{let n=d.length;d.push(ta(e,n===0||n===u,t)),h+=1},ne=e=>{let n=d.length;d.push(na(e,n===0||n===u,t)),g+=1};for(c=0;c!==n;){let a=c;for(;c!==n&&e[c][0]===0;)c+=1;if(a!==c){if(a===0){c>r&&(a=c-r,m=p=a,h=p,g=m);for(let t=a;t!==c;t+=1)ee(e[t][1])}else if(c===n){let t=c-a>r?a+r:c;for(let n=a;n!==t;n+=1)ee(e[n][1])}else{let n=c-a;if(n>i){let o=a+r;for(let t=a;t!==o;t+=1)ee(e[t][1]);d[f]=ia(p,h,m,g,t),f=d.length,d.push(``);let s=n-i;p=h+s,m=g+s,h=p,g=m;for(let t=c-r;t!==c;t+=1)ee(e[t][1])}else for(let t=a;t!==c;t+=1)ee(e[t][1])}}for(;c!==n&&e[c][0]===-1;)te(e[c][1]),c+=1;for(;c!==n&&e[c][0]===1;)ne(e[c][1]),c+=1}return l&&(d[f]=ia(p,h,m,g,t)),d.join(`
`)}function oa(e,t){return e.map((e,n,r)=>{let i=e[1],a=n===0||n===r.length-1;switch(e[0]){case-1:return ta(i,a,t);case 1:return na(i,a,t);default:return ra(i,a,t)}}).join(`
`)}var sa=e=>e,ca=5,la=0;function ua(){return{aAnnotation:`Expected`,aColor:_.green,aIndicator:`-`,bAnnotation:`Received`,bColor:_.red,bIndicator:`+`,changeColor:_.inverse,changeLineTrailingSpaceColor:sa,commonColor:_.dim,commonIndicator:` `,commonLineTrailingSpaceColor:sa,compareKeys:void 0,contextLines:ca,emptyFirstOrLastLinePlaceholder:``,expand:!1,includeChangeCounts:!1,omitAnnotationLines:!1,patchColor:_.yellow,printBasicPrototype:!1,truncateThreshold:la,truncateAnnotation:`... Diff result is truncated`,truncateAnnotationColor:sa}}function da(e={}){var t,n;return{...ua(),...e,compareKeys:(t=e.compareKeys)&&typeof t==`function`?t:void 0,contextLines:typeof(n=e.contextLines)==`number`&&Number.isSafeInteger(n)&&n>=0?n:ca}}function fa(e){return e.length===1&&e[0].length===0}function pa(e){let t=0,n=0;return e.forEach(e=>{switch(e[0]){case-1:t+=1;break;case 1:n+=1}}),{a:t,b:n}}function ma({aAnnotation:e,aColor:t,aIndicator:n,bAnnotation:r,bColor:i,bIndicator:a,includeChangeCounts:o,omitAnnotationLines:s},c){if(s)return``;let l=``,u=``;if(o){let t=String(c.a),i=String(c.b),o=r.length-e.length,s=` `.repeat(Math.max(0,o)),d=` `.repeat(Math.max(0,-o)),f=i.length-t.length,p=` `.repeat(Math.max(0,f)),m=` `.repeat(Math.max(0,-f));l=`${s}  ${n} ${p}${t}`,u=`${d}  ${a} ${m}${i}`}let d=`${n} ${e}${l}`,f=`${a} ${r}${u}`;return`${t(d)}
${i(f)}

`}function ha(e,t,n){return ma(n,pa(e))+(n.expand?oa(e,n):aa(e,n))+(t?n.truncateAnnotationColor(`
${n.truncateAnnotation}`):``)}function ga(e,t,n){let r=da(n),[i,a]=va(fa(e)?[]:e,fa(t)?[]:t,r);return ha(i,a,r)}function _a(e,t,n,r,i){if(fa(e)&&fa(n)&&(e=[],n=[]),fa(t)&&fa(r)&&(t=[],r=[]),e.length!==n.length||t.length!==r.length)return ga(e,t,i);let[a,o]=va(n,r,i),s=0,c=0;return a.forEach(n=>{switch(n[0]){case-1:n[1]=e[s],s+=1;break;case 1:n[1]=t[c],c+=1;break;default:n[1]=t[c],s+=1,c+=1}}),ha(a,o,da(i))}function va(e,t,n){let r=n?.truncateThreshold??!1,i=Math.max(Math.floor(n?.truncateThreshold??0),0),a=r?Math.min(e.length,i):e.length,o=r?Math.min(t.length,i):t.length,s=a!==e.length||o!==t.length,c=(n,r)=>e[n]===t[r],l=[],u=0,d=0;for(Ei(a,o,c,(n,r,i)=>{for(;u!==r;u+=1)l.push(new li(-1,e[u]));for(;d!==i;d+=1)l.push(new li(1,t[d]));for(;n!==0;--n,u+=1,d+=1)l.push(new li(0,t[d]))});u!==a;u+=1)l.push(new li(-1,e[u]));for(;d!==o;d+=1)l.push(new li(1,t[d]));return[l,s]}function ya(e){if(e===void 0)return`undefined`;if(e===null)return`null`;if(Array.isArray(e))return`array`;if(typeof e==`boolean`)return`boolean`;if(typeof e==`function`)return`function`;if(typeof e==`number`)return`number`;if(typeof e==`string`)return`string`;if(typeof e==`bigint`)return`bigint`;if(typeof e==`object`){if(e!=null){if(e.constructor===RegExp)return`regexp`;if(e.constructor===Map)return`map`;if(e.constructor===Set)return`set`;if(e.constructor===Date)return`date`}return`object`}if(typeof e==`symbol`)return`symbol`;throw Error(`value of unknown type: ${e}`)}function ba(e){return e.includes(`\r
`)?`\r
`:`
`}function xa(e,t,n){let r=n?.truncateThreshold??!1,i=Math.max(Math.floor(n?.truncateThreshold??0),0),a=e.length,o=t.length;if(r){let n=e.includes(`
`),r=t.includes(`
`),s=ba(e),c=ba(t),l=n?`${e.split(s,i).join(s)}
`:e,u=r?`${t.split(c,i).join(c)}
`:t;a=l.length,o=u.length}let s=a!==e.length||o!==t.length,c=(n,r)=>e[n]===t[r],l=0,u=0,d=[];return Ei(a,o,c,(n,r,i)=>{l!==r&&d.push(new li(-1,e.slice(l,r))),u!==i&&d.push(new li(1,t.slice(u,i))),l=r+n,u=i+n,d.push(new li(0,t.slice(i,u)))}),l!==a&&d.push(new li(-1,e.slice(l))),u!==o&&d.push(new li(1,t.slice(u))),[d,s]}function Sa(e,t,n){return t.reduce((t,r)=>t+(r[0]===0?r[1]:r[0]===e&&r[1].length!==0?n(r[1]):``),``)}var Ca=class{op;line;lines;changeColor;constructor(e,t){this.op=e,this.line=[],this.lines=[],this.changeColor=t}pushSubstring(e){this.pushDiff(new li(this.op,e))}pushLine(){this.lines.push(this.line.length===1?this.line[0][0]===this.op?this.line[0]:new li(this.op,this.line[0][1]):new li(this.op,Sa(this.op,this.line,this.changeColor))),this.line.length=0}isLineEmpty(){return this.line.length===0}pushDiff(e){this.line.push(e)}align(e){let t=e[1];if(t.includes(`
`)){let e=t.split(`
`),n=e.length-1;e.forEach((e,t)=>{t<n?(this.pushSubstring(e),this.pushLine()):e.length!==0&&this.pushSubstring(e)})}else this.pushDiff(e)}moveLinesTo(e){this.isLineEmpty()||this.pushLine(),e.push(...this.lines),this.lines.length=0}},wa=class{deleteBuffer;insertBuffer;lines;constructor(e,t){this.deleteBuffer=e,this.insertBuffer=t,this.lines=[]}pushDiffCommonLine(e){this.lines.push(e)}pushDiffChangeLines(e){let t=e[1].length===0;(!t||this.deleteBuffer.isLineEmpty())&&this.deleteBuffer.pushDiff(e),(!t||this.insertBuffer.isLineEmpty())&&this.insertBuffer.pushDiff(e)}flushChangeLines(){this.deleteBuffer.moveLinesTo(this.lines),this.insertBuffer.moveLinesTo(this.lines)}align(e){let t=e[0],n=e[1];if(n.includes(`
`)){let e=n.split(`
`),r=e.length-1;e.forEach((e,n)=>{if(n===0){let n=new li(t,e);this.deleteBuffer.isLineEmpty()&&this.insertBuffer.isLineEmpty()?(this.flushChangeLines(),this.pushDiffCommonLine(n)):(this.pushDiffChangeLines(n),this.flushChangeLines())}else n<r?this.pushDiffCommonLine(new li(t,e)):e.length!==0&&this.pushDiffChangeLines(new li(t,e))})}else this.pushDiffChangeLines(e)}getLines(){return this.flushChangeLines(),this.lines}};function Ta(e,t){let n=new Ca(-1,t),r=new Ca(1,t),i=new wa(n,r);return e.forEach(e=>{switch(e[0]){case-1:n.align(e);break;case 1:r.align(e);break;default:i.align(e)}}),i.getLines()}function Ea(e,t){if(t){let t=e.length-1;return e.some((e,n)=>e[0]===0&&(n!==t||e[1]!==`
`))}return e.some(e=>e[0]===0)}function eo(e,t,n){if(e!==t&&e.length!==0&&t.length!==0){let r=e.includes(`
`)||t.includes(`
`),[i,a]=to(r?`${e}
`:e,r?`${t}
`:t,!0,n);if(Ea(i,r)){let e=da(n);return ha(Ta(i,e.changeColor),a,e)}}return ga(e.split(`
`),t.split(`
`),n)}function to(e,t,n,r){let[i,a]=xa(e,t,r);return n&&pi(i),[i,a]}function no(e,t){let{commonColor:n}=da(t);return n(e)}var{AsymmetricMatcher:ro,DOMCollection:io,DOMElement:ao,Immutable:oo,ReactElement:so,ReactTestComponent:co}=hr,lo=[co,so,ao,io,oo,ro,hr.Error],uo={maxDepth:20,plugins:lo},fo={callToJSON:!1,maxDepth:8,plugins:lo},po=(e,t)=>t;function mo(e,t,n,r=po){if(Object.is(e,t))return``;let i=ya(e),a=i,o=!1;if(i===`object`&&typeof e.asymmetricMatch==`function`){if(e.$$typeof!==Symbol.for(`jest.asymmetricMatcher`)||typeof e.getExpectedType!=`function`)return;a=e.getExpectedType(),o=a===`string`}if(a!==ya(t)){let{aAnnotation:i,aColor:a,aIndicator:o,bAnnotation:s,bColor:c,bIndicator:l}=da(n),u=yo(fo,n),d=mr(e,u),f=mr(t,u),p=1e5;function m(e){return e.length<=p?e:`${e.slice(0,p)}...`}return d=r(`expected`,m(d)),f=r(`actual`,m(f)),`${a(`${o} ${i}:`)}
${d}

${c(`${l} ${s}:`)}
${f}`}if(!o)switch(i){case`string`:return ga(e.split(`
`),t.split(`
`),n);case`boolean`:case`number`:return ho(e,t,n,r);case`map`:return vo(go(e),go(t),n,r);case`set`:return vo(_o(e),_o(t),n,r);default:return vo(e,t,n,r)}}function ho(e,t,n,r=po){let i=r(`expected`,mr(e,uo)),a=r(`actual`,mr(t,uo));return i===a?``:ga(i.split(`
`),a.split(`
`),n)}function go(e){return new Map(Array.from(e.entries()).sort())}function _o(e){return new Set(Array.from(e.values()).sort())}function vo(e,t,n,r=po){let i,a=!1;try{i=bo(e,t,yo(uo,n),n,r)}catch{a=!0}let o=no(Si,n);return i!==void 0&&i!==o||(i=bo(e,t,yo(fo,n),n,r))===o||a||(i=`${no(Ci,n)}

${i}`),i}function yo(e,t){let{compareKeys:n,printBasicPrototype:r,maxDepth:i}=da(t);return{...e,compareKeys:n,printBasicPrototype:r,maxDepth:i??e.maxDepth}}function bo(e,t,n,r,i=po){let a={...n,indent:0},o=mr(e,a),s=mr(t,a);if(o===s)return no(Si,r);{let a=i(`expected`,mr(e,n)),c=i(`actual`,mr(t,n));return _a(a.split(`
`),c.split(`
`),o.split(`
`),s.split(`
`),r)}}var xo=2e4;function So(e){return ni(e)===`Object`&&typeof e.asymmetricMatch==`function`}function Co(e,t){let n=ni(e);return n===ni(t)&&(n===`Object`||n===`Array`)}function wo(e,t,n,r){let{aAnnotation:i,bAnnotation:a}=da(n);if(typeof t==`string`&&typeof e==`string`&&t.length>0&&e.length>0&&t.length<=xo&&e.length<=xo&&t!==e){if(t.includes(`
`)||e.includes(`
`))return eo(t,e,n);let[r]=to(t,e,!0),o=r.some(e=>e[0]===0),s=rs(i,a);return`${s(i)+function(e){return _.green(as(Cr(e)))}(os(r,-1,o))}
${s(a)+function(e){return _.red(as(Cr(e)))}(os(r,1,o))}`}let o=ai(t,{forceWritable:!0}),{replacedExpected:s,replacedActual:c}=To(ai(e,{forceWritable:!0}),o);return mo(s,c,n,r?function(e){return(t,n)=>(e[t]=n,n)}(r):po)}function To(e,t,n=new WeakSet,r=new WeakSet){if(e instanceof Error&&t instanceof Error&&e.cause!==void 0&&t.cause===void 0)return delete e.cause,{replacedActual:e,replacedExpected:t};if(So(t)){let i=es(t,e);return i===void 0?{replacedActual:e,replacedExpected:t}:To(e,i,n,r)}if(So(e)){let i=es(e,t);return i===void 0?{replacedActual:e,replacedExpected:t}:To(i,t,n,r)}return e===t||!Co(e,t)||n.has(e)||r.has(t)||(n.add(e),r.add(t),ri(t).forEach(i=>{let a=t[i],o=e[i];if(So(a)){if(a.asymmetricMatch(o)){t[i]=o;return}}else if(So(o)){if(o.asymmetricMatch(a)){e[i]=a;return}}else if(!Co(o,a))return;let s=To(o,a,n,r);s.replacedActual!==o&&(e[i]=s.replacedActual),s.replacedExpected!==a&&(t[i]=s.replacedExpected)})),{replacedActual:e,replacedExpected:t}}function Eo(e){if(!So(e))return!1;let t=e.toString();return t===`ObjectContaining`||t===`ArrayContaining`}function es(e,t){if(!Eo(e)||e.asymmetricMatch(t))return;let n=e.sample;if(e.toString()===`ArrayContaining`)return Array.isArray(n)&&Array.isArray(t)?ts(e,n,t):void 0;if(ni(n)===`Object`&&ni(t)===`Object`){let e=Object.create(Object.getPrototypeOf(t),Object.getOwnPropertyDescriptors(t));return Object.defineProperties(e,Object.getOwnPropertyDescriptors(n))}}function ts(e,t,n){let r=(t,n)=>Object.create(e,{sample:{value:[n]}}).asymmetricMatch(t),i=[],a=[];for(let e of t)r(n,e)?i.push(e):a.push(e);let o=n.map((e,t)=>t).filter(e=>!r(i,n[e])),s=[...n];for(let e of a){let t=o.findIndex(t=>ns(e,n[t]));t===-1?s.push(e):s[o.splice(t,1)[0]]=e}return s}function ns(e,t){return So(e)?Eo(e)&&Co(t,e.sample):Co(t,e)}function rs(...e){let t=e.reduce((e,t)=>t.length>e?t.length:e,0);return e=>`${e}: ${` `.repeat(t-e.length)}`}var is=`·`;function as(e){return e.replace(/\s+$/gm,e=>is.repeat(e.length))}function os(e,t,n){return e.reduce((e,r)=>e+(r[0]===0?r[1]:r[0]===t?n?_.inverse(r[1]):r[1]:``),``)}var{bind:ss,call:cs}=Function.prototype,ls=ss.bind(cs),us=globalThis.WeakRef;ls(Array.prototype.at),ls(Array.prototype.push),ls(Array.prototype.shift),ls(Set.prototype.add),ls(Set.prototype.clear);var ds=ls(Set.prototype.delete);ls(Set.prototype.has),ls(WeakMap.prototype.get),ls(WeakMap.prototype.set),ls(us.prototype.deref),ls(FinalizationRegistry.prototype.register),ls(String.prototype.includes);function fs(e){return typeof e==`function`&&`_isMockFunction`in e&&e._isMockFunction===!0}var ps=new Set,ms=new Set;new FinalizationRegistry(e=>{ds(ps,e),ds(ms,e)});var hs=`@@__IMMUTABLE_RECORD__@@`,gs=`@@__IMMUTABLE_ITERABLE__@@`,_s=Object.getPrototypeOf({});function vs(e){return e instanceof Error?`<unserializable>: ${e.message}`:typeof e==`string`?`<unserializable>: ${e}`:`<unserializable>`}function ys(e,t=new WeakMap){if(!e||typeof e==`string`)return e;if(e instanceof Error&&`toJSON`in e&&typeof e.toJSON==`function`){let n=e.toJSON();return n&&n!==e&&typeof n==`object`&&(typeof e.message==`string`&&bs(()=>n.message??=xs(e.message)),typeof e.stack==`string`&&bs(()=>n.stack??=e.stack),typeof e.name==`string`&&bs(()=>n.name??=e.name),e.cause!=null&&bs(()=>n.cause??=ys(e.cause,t))),ys(n,t)}if(typeof e==`function`)return`Function<${e.name||`anonymous`}>`;if(typeof e==`symbol`)return e.toString();if(typeof e!=`object`)return e;if(typeof Buffer<`u`&&e instanceof Buffer)return`<Buffer(${e.length}) ...>`;if(typeof Uint8Array<`u`&&e instanceof Uint8Array)return`<Uint8Array(${e.length}) ...>`;if(e&&(e[gs]||e[hs]))return ys(e.toJSON(),t);if(e instanceof Promise||e.constructor&&e.constructor.prototype===`AsyncFunction`)return`Promise`;if(typeof Element<`u`&&e instanceof Element)return e.tagName;if(typeof e.toJSON==`function`)return ys(e.toJSON(),t);if(t.has(e))return t.get(e);if(Array.isArray(e)){let n=Array(e.length);return t.set(e,n),e.forEach((e,r)=>{try{n[r]=ys(e,t)}catch(e){n[r]=vs(e)}}),n}{let n=Object.create(null);t.set(e,n);let r=e;for(;r&&r!==_s;)Object.getOwnPropertyNames(r).forEach(r=>{if(!(r in n))try{n[r]=ys(e[r],t)}catch(e){delete n[r],n[r]=vs(e)}}),r=Object.getPrototypeOf(r);return e instanceof Error&&bs(()=>n.message=xs(e.message)),n}}function bs(e){try{return e()}catch{}}function xs(e){return e.replace(/\(0\s?,\s?__vite_ssr_import_\d+__.(\w+)\)/g,`$1`).replace(/__(vite_ssr_import|vi_import)_\d+__\./g,``).replace(/getByTestId('__vitest_\d+__')/g,`page`)}function Ss(e,t,n=new WeakSet){if(!e||typeof e!=`object`)return{message:String(e)};let r=e;if(r.showDiff||r.showDiff===void 0&&r.expected!==void 0&&r.actual!==void 0){let e={...t,...r.diffOptions};r.diff=wo(r.actual,r.expected,e,r),r.expected=Cs(r.expected,e),r.actual=Cs(r.actual,e)}try{!n.has(r)&&typeof r.cause==`object`&&(n.add(r),r.cause=Ss(r.cause,t,n))}catch{}try{return ys(r)}catch(e){return ys(Error(`Failed to fully serialize error: ${e?.message}
Inner error message: ${r?.message}`))}}function Cs(e,t){return typeof e==`string`?e:mr(e,function(e){return yo(uo,e)}(t))}var ws=Object.defineProperty,Ts=(e,t,n)=>t in e?ws(e,t,{enumerable:!0,configurable:!0,writable:!0,value:n}):e[t]=n,x=(e,t)=>ws(e,`name`,{value:t,configurable:!0}),Es=(e,t)=>{for(var n in t)ws(e,n,{get:t[n],enumerable:!0})},ec=(e,t,n)=>Ts(e,typeof t==`symbol`?t:t+``,n),tc={};Es(tc,{addChainableMethod:()=>df,addLengthGuard:()=>Sd,addMethod:()=>ef,addProperty:()=>bd,checkError:()=>nc,compareByInspect:()=>pf,eql:()=>bu,events:()=>gd,expectTypes:()=>pc,flag:()=>S,getActual:()=>mc,getMessage:()=>pu,getName:()=>yf,getOperator:()=>vf,getOwnEnumerableProperties:()=>hf,getOwnEnumerablePropertySymbols:()=>mf,getPathInfo:()=>md,hasProperty:()=>dd,inspect:()=>T,isNaN:()=>gf,isNumeric:()=>xf,isProxyEnabled:()=>yd,isRegExp:()=>bf,objDisplay:()=>fu,overwriteChainableMethod:()=>ff,overwriteMethod:()=>nf,overwriteProperty:()=>tf,proxify:()=>Td,test:()=>uc,transferFlags:()=>mu,type:()=>C});var nc={};Es(nc,{compatibleConstructor:()=>oc,compatibleInstance:()=>ac,compatibleMessage:()=>sc,getConstructorName:()=>cc,getMessage:()=>lc});function rc(e){return e instanceof Error||Object.prototype.toString.call(e)===`[object Error]`}x(rc,`isErrorInstance`);function ic(e){return Object.prototype.toString.call(e)===`[object RegExp]`}x(ic,`isRegExp`);function ac(e,t){return rc(t)&&e===t}x(ac,`compatibleInstance`);function oc(e,t){return rc(t)?e.constructor===t.constructor||e instanceof t.constructor:(typeof t==`object`||typeof t==`function`)&&t.prototype?e.constructor===t||e instanceof t:!1}x(oc,`compatibleConstructor`);function sc(e,t){let n=typeof e==`string`?e:e.message;return n===void 0?!1:ic(t)?t.test(n):typeof t==`string`&&n.indexOf(t)!==-1}x(sc,`compatibleMessage`);function cc(e){let t=e;return rc(e)?t=e.constructor.name:typeof e==`function`&&(t=e.name)===``&&(t=new e().name||t),t}x(cc,`getConstructorName`);function lc(e){let t=``;return e&&e.message?t=e.message:typeof e==`string`&&(t=e),t}x(lc,`getMessage`);function S(e,t,n){let r=e.__flags||=Object.create(null);if(arguments.length===3)r[t]=n;else return r[t]}x(S,`flag`);function uc(e,t){let n=S(e,`negate`),r=t[0];return n?!r:r}x(uc,`test`);function C(e){if(e===void 0)return`undefined`;if(e===null)return`null`;let t=e[Symbol.toStringTag];return typeof t==`string`?t:Object.prototype.toString.call(e).slice(8,-1)}x(C,`type`);var dc=`captureStackTrace`in Error,fc=class e extends Error{constructor(t=`Unspecified AssertionError`,n,r){super(t),ec(this,`message`),this.message=t,dc&&Error.captureStackTrace(this,r||e);for(let e in n)e in this||(this[e]=n[e])}get name(){return`AssertionError`}get ok(){return!1}toJSON(e){return{...this,name:this.name,message:this.message,ok:!1,stack:e===!1?void 0:this.stack}}};x(fc,`AssertionError`);var w=fc;function pc(e,t){let n=S(e,`message`),r=S(e,`ssfi`);n=n?n+`: `:``,e=S(e,`object`),(t=t.map(function(e){return e.toLowerCase()})).sort();let i=t.map(function(e,n){let r=~[`a`,`e`,`i`,`o`,`u`].indexOf(e.charAt(0))?`an`:`a`;return(t.length>1&&n===t.length-1?`or `:``)+r+` `+e}).join(`, `),a=C(e).toLowerCase();if(!t.some(function(e){return a===e}))throw new w(n+`object tested must be `+i+`, but `+a+` given`,void 0,r)}x(pc,`expectTypes`);function mc(e,t){return t.length>4?t[4]:e._obj}x(mc,`getActual`);var hc={bold:[`1`,`22`],dim:[`2`,`22`],italic:[`3`,`23`],underline:[`4`,`24`],inverse:[`7`,`27`],hidden:[`8`,`28`],strike:[`9`,`29`],black:[`30`,`39`],red:[`31`,`39`],green:[`32`,`39`],yellow:[`33`,`39`],blue:[`34`,`39`],magenta:[`35`,`39`],cyan:[`36`,`39`],white:[`37`,`39`],brightblack:[`30;1`,`39`],brightred:[`31;1`,`39`],brightgreen:[`32;1`,`39`],brightyellow:[`33;1`,`39`],brightblue:[`34;1`,`39`],brightmagenta:[`35;1`,`39`],brightcyan:[`36;1`,`39`],brightwhite:[`37;1`,`39`],grey:[`90`,`39`]},gc={special:`cyan`,number:`yellow`,bigint:`yellow`,boolean:`yellow`,undefined:`grey`,null:`bold`,string:`green`,symbol:`green`,date:`magenta`,regexp:`red`},_c=`…`;function vc(e,t){let n=hc[gc[t]]||hc[t]||``;return n?`[${n[0]}m${String(e)}[${n[1]}m`:String(e)}x(vc,`colorise`);function yc({showHidden:e=!1,depth:t=2,colors:n=!1,customInspect:r=!0,showProxy:i=!1,maxArrayLength:a=1/0,breakLength:o=1/0,seen:s=[],truncate:c=1/0,stylize:l=String}={},u){let d={showHidden:!!e,depth:Number(t),colors:!!n,customInspect:!!r,showProxy:!!i,maxArrayLength:Number(a),breakLength:Number(o),truncate:Number(c),seen:s,inspect:u,stylize:l};return d.colors&&(d.stylize=vc),d}x(yc,`normaliseOptions`);function bc(e){return e>=`\ud800`&&e<=`\udbff`}x(bc,`isHighSurrogate`);function xc(e,t,n=_c){e=String(e);let r=n.length,i=e.length;if(r>t&&i>r)return n;if(i>t&&i>r){let i=t-r;return i>0&&bc(e[i-1])&&--i,`${e.slice(0,i)}${n}`}return e}x(xc,`truncate`);function Sc(e,t,n,r=`, `){n||=t.inspect;let i=e.length;if(i===0)return``;let a=t.truncate,o=``,s=``,c=``;for(let l=0;l<i;l+=1){let i=l+1===e.length,u=l+2===e.length;c=`${_c}(${e.length-l})`;let d=e[l];t.truncate=a-o.length-(i?0:r.length);let f=s||n(d,t)+(i?``:r),p=o.length+f.length,m=p+c.length;if(i&&p>a&&o.length+c.length<=a||!i&&!u&&m>a||(s=i?``:n(e[l+1],t)+(u?``:r),!i&&u&&m>a&&p+s.length>a))break;if(o+=f,!i&&!u&&p+s.length>=a){c=`${_c}(${e.length-l-1})`;break}c=``}return`${o}${c}`}x(Sc,`inspectList`);function Cc(e){return e.match(/^[a-zA-Z_][a-zA-Z_0-9]*$/)?e:JSON.stringify(e).replace(/'/g,`\\'`).replace(/\\"/g,`"`).replace(/(^"|"$)/g,`'`)}x(Cc,`quoteComplexKey`);function wc([e,t],n){return n.truncate-=2,typeof e==`string`?e=Cc(e):typeof e!=`number`&&(e=`[${n.inspect(e,n)}]`),n.truncate-=e.length,t=n.inspect(t,n),`${e}: ${t}`}x(wc,`inspectProperty`);function Tc(e,t){let n=Object.keys(e).slice(e.length);if(!e.length&&!n.length)return`[]`;t.truncate-=4;let r=Sc(e,t);t.truncate-=r.length;let i=``;return n.length&&(i=Sc(n.map(t=>[t,e[t]]),t,wc)),`[ ${r}${i?`, ${i}`:``} ]`}x(Tc,`inspectArray`);var Ec=x(e=>typeof Buffer==`function`&&e instanceof Buffer?`Buffer`:e[Symbol.toStringTag]?e[Symbol.toStringTag]:e.constructor.name,`getArrayName`);function el(e,t){let n=Ec(e);t.truncate-=n.length+4;let r=Object.keys(e).slice(e.length);if(!e.length&&!r.length)return`${n}[]`;let i=``;for(let n=0;n<e.length;n++){let r=`${t.stylize(xc(e[n],t.truncate),`number`)}${n===e.length-1?``:`, `}`;if(t.truncate-=r.length,e[n]!==e.length&&t.truncate<=3){i+=`${_c}(${e.length-e[n]+1})`;break}i+=r}let a=``;return r.length&&(a=Sc(r.map(t=>[t,e[t]]),t,wc)),`${n}[ ${i}${a?`, ${a}`:``} ]`}x(el,`inspectTypedArray`);function tl(e,t){let n=e.toJSON();if(n===null)return`Invalid Date`;let r=n.split(`T`),i=r[0];return t.stylize(`${i}T${xc(r[1],t.truncate-i.length-1)}`,`date`)}x(tl,`inspectDate`);function nl(e,t){let n=e[Symbol.toStringTag]||`Function`,r=e.name;return r?t.stylize(`[${n} ${xc(r,t.truncate-11)}]`,`special`):t.stylize(`[${n}]`,`special`)}x(nl,`inspectFunction`);function rl([e,t],n){return n.truncate-=4,e=n.inspect(e,n),n.truncate-=e.length,t=n.inspect(t,n),`${e} => ${t}`}x(rl,`inspectMapEntry`);function il(e){let t=[];return e.forEach((e,n)=>{t.push([n,e])}),t}x(il,`mapToEntries`);function al(e,t){return e.size===0?`Map{}`:(t.truncate-=7,`Map{ ${Sc(il(e),t,rl)} }`)}x(al,`inspectMap`);var ol=Number.isNaN||(e=>e!==e);function sl(e,t){return ol(e)?t.stylize(`NaN`,`number`):e===1/0?t.stylize(`Infinity`,`number`):e===-1/0?t.stylize(`-Infinity`,`number`):e===0?t.stylize(1/e==1/0?`+0`:`-0`,`number`):t.stylize(xc(String(e),t.truncate),`number`)}x(sl,`inspectNumber`);function cl(e,t){let n=xc(e.toString(),t.truncate-1);return n!==_c&&(n+=`n`),t.stylize(n,`bigint`)}x(cl,`inspectBigInt`);function ll(e,t){let n=e.toString().split(`/`)[2],r=t.truncate-(2+n.length),i=e.source;return t.stylize(`/${xc(i,r)}/${n}`,`regexp`)}x(ll,`inspectRegExp`);function ul(e){let t=[];return e.forEach(e=>{t.push(e)}),t}x(ul,`arrayFromSet`);function dl(e,t){return e.size===0?`Set{}`:(t.truncate-=7,`Set{ ${Sc(ul(e),t)} }`)}x(dl,`inspectSet`);var fl=RegExp(`['\\u0000-\\u001f\\u007f-\\u009f\\u00ad\\u0600-\\u0604\\u070f\\u17b4\\u17b5\\u200c-\\u200f\\u2028-\\u202f\\u2060-\\u206f\\ufeff\\ufff0-\\uffff]`,`g`),pl={"\b":`\\b`,"	":`\\t`,"\n":`\\n`,"\f":`\\f`,"\r":`\\r`,"'":`\\'`,"\\":`\\\\`},ml=16,hl=4;function gl(e){return pl[e]||`\\u${`0000${e.charCodeAt(0).toString(ml)}`.slice(-hl)}`}x(gl,`escape`);function _l(e,t){return fl.test(e)&&(e=e.replace(fl,gl)),t.stylize(`'${xc(e,t.truncate-2)}'`,`string`)}x(_l,`inspectString`);function vl(e){return`description`in Symbol.prototype?e.description?`Symbol(${e.description})`:`Symbol()`:e.toString()}x(vl,`inspectSymbol`);var yl=x(()=>`Promise{…}`,`getPromiseValue`);function bl(e,t){let n=Object.getOwnPropertyNames(e),r=Object.getOwnPropertySymbols?Object.getOwnPropertySymbols(e):[];if(n.length===0&&r.length===0)return`{}`;if(t.truncate-=4,t.seen=t.seen||[],t.seen.includes(e))return`[Circular]`;t.seen.push(e);let i=Sc(n.map(t=>[t,e[t]]),t,wc),a=Sc(r.map(t=>[t,e[t]]),t,wc);t.seen.pop();let o=``;return i&&a&&(o=`, `),`{ ${i}${o}${a} }`}x(bl,`inspectObject`);var xl=typeof Symbol<`u`&&Symbol.toStringTag?Symbol.toStringTag:!1;function Sl(e,t){let n=``;return xl&&xl in e&&(n=e[xl]),(n||=e.constructor.name)&&n!==`_class`||(n=`<Anonymous Class>`),t.truncate-=n.length,`${n}${bl(e,t)}`}x(Sl,`inspectClass`);function Cl(e,t){return e.length===0?`Arguments[]`:(t.truncate-=13,`Arguments[ ${Sc(e,t)} ]`)}x(Cl,`inspectArguments`);var wl=[`stack`,`line`,`column`,`name`,`message`,`fileName`,`lineNumber`,`columnNumber`,`number`,`description`,`cause`];function Tl(e,t){let n=Object.getOwnPropertyNames(e).filter(e=>wl.indexOf(e)===-1),r=e.name;t.truncate-=r.length;let i=``;if(typeof e.message==`string`?i=xc(e.message,t.truncate):n.unshift(`message`),i=i?`: ${i}`:``,t.truncate-=i.length+5,t.seen=t.seen||[],t.seen.includes(e))return`[Circular]`;t.seen.push(e);let a=Sc(n.map(t=>[t,e[t]]),t,wc);return`${r}${i}${a?` { ${a} }`:``}`}x(Tl,`inspectObject`);function El([e,t],n){return n.truncate-=3,t?`${n.stylize(String(e),`yellow`)}=${n.stylize(`"${t}"`,`string`)}`:`${n.stylize(String(e),`yellow`)}`}x(El,`inspectAttribute`);function eu(e,t){return Sc(e,t,tu,`
`)}x(eu,`inspectNodeCollection`);function tu(e,t){switch(e.nodeType){case 1:return nu(e,t);case 3:return t.inspect(e.data,t);default:return t.inspect(e,t)}}x(tu,`inspectNode`);function nu(e,t){let n=e.getAttributeNames(),r=e.tagName.toLowerCase(),i=t.stylize(`<${r}`,`special`),a=t.stylize(`>`,`special`),o=t.stylize(`</${r}>`,`special`);t.truncate-=r.length*2+5;let s=``;n.length>0&&(s+=` `,s+=Sc(n.map(t=>[t,e.getAttribute(t)]),t,El,` `)),t.truncate-=s.length;let c=t.truncate,l=eu(e.children,t);return l&&l.length>c&&(l=`${_c}(${e.children.length})`),`${i}${s}${a}${l}${o}`}x(nu,`inspectHTML`);var ru=typeof Symbol==`function`&&typeof Symbol.for==`function`?Symbol.for(`chai/inspect`):`@@chai/inspect`,iu=Symbol.for(`nodejs.util.inspect.custom`),au=new WeakMap,ou={},su={undefined:x((e,t)=>t.stylize(`undefined`,`undefined`),`undefined`),null:x((e,t)=>t.stylize(`null`,`null`),`null`),boolean:x((e,t)=>t.stylize(String(e),`boolean`),`boolean`),Boolean:x((e,t)=>t.stylize(String(e),`boolean`),`Boolean`),number:sl,Number:sl,bigint:cl,BigInt:cl,string:_l,String:_l,function:nl,Function:nl,symbol:vl,Symbol:vl,Array:Tc,Date:tl,Map:al,Set:dl,RegExp:ll,Promise:yl,WeakSet:x((e,t)=>t.stylize(`WeakSet{…}`,`special`),`WeakSet`),WeakMap:x((e,t)=>t.stylize(`WeakMap{…}`,`special`),`WeakMap`),Arguments:Cl,Int8Array:el,Uint8Array:el,Uint8ClampedArray:el,Int16Array:el,Uint16Array:el,Int32Array:el,Uint32Array:el,Float32Array:el,Float64Array:el,Generator:x(()=>``,`Generator`),DataView:x(()=>``,`DataView`),ArrayBuffer:x(()=>``,`ArrayBuffer`),Error:Tl,HTMLCollection:eu,NodeList:eu},cu=x((e,t,n,r)=>ru in e&&typeof e[ru]==`function`?e[ru](t):iu in e&&typeof e[iu]==`function`?e[iu](t.depth,t,r):`inspect`in e&&typeof e.inspect==`function`?e.inspect(t.depth,t):`constructor`in e&&au.has(e.constructor)?au.get(e.constructor)(e,t):ou[n]?ou[n](e,t):``,`inspectCustom`),lu=Object.prototype.toString;function uu(e,t={}){let n=yc(t,uu),{customInspect:r}=n,i=e===null?`null`:typeof e;if(i===`object`&&(i=lu.call(e).slice(8,-1)),i in su)return su[i](e,n);if(r&&e){let t=cu(e,n,i,uu);if(t)return typeof t==`string`?t:uu(t,n)}let a=e?Object.getPrototypeOf(e):!1;return a===Object.prototype||a===null?bl(e,n):e&&typeof HTMLElement==`function`&&e instanceof HTMLElement?nu(e,n):`constructor`in e?e.constructor===Object?bl(e,n):Sl(e,n):e===Object(e)?bl(e,n):n.stylize(String(e),i)}x(uu,`inspect`);var du={includeStack:!1,showDiff:!0,truncateThreshold:40,useProxy:!0,proxyExcludedKeys:[`then`,`catch`,`inspect`,`toJSON`],deepEqual:null};function T(e,t,n,r){return uu(e,{colors:r,depth:n===void 0?2:n,showHidden:t,truncate:du.truncateThreshold?du.truncateThreshold:1/0})}x(T,`inspect`);function fu(e){let t=T(e),n=Object.prototype.toString.call(e);if(du.truncateThreshold&&t.length>=du.truncateThreshold){if(n===`[object Function]`){let t=e;return!t.name||t.name===``?`[Function]`:`[Function: `+t.name+`]`}if(n===`[object Array]`)return`[ Array(`+e.length+`) ]`;if(n===`[object Object]`){let t=Object.keys(e);return`{ Object (`+(t.length>2?t.splice(0,2).join(`, `)+`, ...`:t.join(`, `))+`) }`}return t}return t}x(fu,`objDisplay`);function pu(e,t){let n=S(e,`negate`),r=S(e,`object`),i=t[3],a=mc(e,t),o=n?t[2]:t[1],s=S(e,`message`);typeof o==`function`&&(o=o());let c=(o||``).replace(/#\{(this|act|exp)\}/g,function(e,t){return fu(t===`this`?r:t===`act`?a:i)});return s?s+`: `+c:c}x(pu,`getMessage`);function mu(e,t,n){let r=e,i=t,a=r.__flags||=Object.create(null),o=i.__flags||=Object.create(null);n=arguments.length!==3||n;for(let e in a)(n||e!==`object`&&e!==`ssfi`&&e!==`lockSsfi`&&e!=`message`)&&(o[e]=a[e])}x(mu,`transferFlags`);function hu(e){if(e===void 0)return`undefined`;if(e===null)return`null`;let t=e[Symbol.toStringTag];return typeof t==`string`?t:Object.prototype.toString.call(e).slice(8,-1)}x(hu,`type`);function gu(){this._key=`chai/deep-eql__`+Math.random()+Date.now()}x(gu,`FakeMap`),gu.prototype={get:x(function(e){return e[this._key]},`get`),set:x(function(e,t){Object.isExtensible(e)&&Object.defineProperty(e,this._key,{value:t,configurable:!0})},`set`)};var _u=typeof WeakMap==`function`?WeakMap:gu;function vu(e,t,n){if(!n||ld(e)||ld(t))return null;var r=n.get(e);if(r){var i=r.get(t);if(typeof i==`boolean`)return i}return null}x(vu,`memoizeCompare`);function yu(e,t,n,r){if(!(!n||ld(e)||ld(t))){var i=n.get(e);i?i.set(t,r):((i=new _u).set(t,r),n.set(e,i))}}x(yu,`memoizeSet`);var bu=xu;function xu(e,t,n){if(n&&n.comparator)return Cu(e,t,n);var r=Su(e,t);return r===null?Cu(e,t,n):r}x(xu,`deepEqual`);function Su(e,t){return e===t?e!==0||1/e==1/t:e!==e&&t!==t?!0:ld(e)||ld(t)?!1:null}x(Su,`simpleEqual`);function Cu(e,t,n){n||={},n.memoize=n.memoize===!1?!1:n.memoize||new _u;var r=n&&n.comparator,i=vu(e,t,n.memoize);if(i!==null)return i;var a=vu(t,e,n.memoize);if(a!==null)return a;if(r){var o=r(e,t);if(o===!1||o===!0)return yu(e,t,n.memoize,o),o;var s=Su(e,t);if(s!==null)return s}var c=hu(e);if(c!==hu(t))return yu(e,t,n.memoize,!1),!1;yu(e,t,n.memoize,!0);var l=wu(e,t,c,n);return yu(e,t,n.memoize,l),l}x(Cu,`extensiveDeepEqual`);function wu(e,t,n,r){switch(n){case`String`:case`Number`:case`Boolean`:case`Date`:return xu(e.valueOf(),t.valueOf());case`Promise`:case`Symbol`:case`function`:case`WeakMap`:case`WeakSet`:return e===t;case`Error`:return sd(e,t,[`name`,`message`,`code`],r);case`Arguments`:case`Int8Array`:case`Uint8Array`:case`Uint8ClampedArray`:case`Int16Array`:case`Uint16Array`:case`Int32Array`:case`Uint32Array`:case`Float32Array`:case`Float64Array`:case`Array`:return ed(e,t,r);case`RegExp`:return Tu(e,t);case`Generator`:return td(e,t,r);case`DataView`:return ed(new Uint8Array(e.buffer),new Uint8Array(t.buffer),r);case`ArrayBuffer`:return ed(new Uint8Array(e),new Uint8Array(t),r);case`Set`:case`Map`:return Eu(e,t,r);case`Temporal.PlainDate`:case`Temporal.PlainTime`:case`Temporal.PlainDateTime`:case`Temporal.Instant`:case`Temporal.ZonedDateTime`:case`Temporal.PlainYearMonth`:case`Temporal.PlainMonthDay`:return e.equals(t);case`Temporal.Duration`:return e.total(`nanoseconds`)===t.total(`nanoseconds`);case`Temporal.TimeZone`:case`Temporal.Calendar`:return e.toString()===t.toString();default:return cd(e,t,r)}}x(wu,`extensiveDeepEqualByType`);function Tu(e,t){return e.toString()===t.toString()}x(Tu,`regexpEqual`);function Eu(e,t,n){try{if(e.size!==t.size)return!1;if(e.size===0)return!0}catch{return!1}var r=[],i=[];return e.forEach(x(function(e,t){r.push([e,t])},`gatherEntries`)),t.forEach(x(function(e,t){i.push([e,t])},`gatherEntries`)),ed(r.sort(),i.sort(),n)}x(Eu,`entriesEqual`);function ed(e,t,n){var r=e.length;if(r!==t.length)return!1;if(r===0)return!0;for(var i=-1;++i<r;)if(xu(e[i],t[i],n)===!1)return!1;return!0}x(ed,`iterableEqual`);function td(e,t,n){return ed(id(e),id(t),n)}x(td,`generatorEqual`);function nd(e){return typeof Symbol<`u`&&typeof e==`object`&&Symbol.iterator!==void 0&&typeof e[Symbol.iterator]==`function`}x(nd,`hasIteratorFunction`);function rd(e){if(nd(e))try{return id(e[Symbol.iterator]())}catch{return[]}return[]}x(rd,`getIteratorEntries`);function id(e){for(var t=e.next(),n=[t.value];t.done===!1;)t=e.next(),n.push(t.value);return n}x(id,`getGeneratorEntries`);function ad(e){var t=[];for(var n in e)t.push(n);return t}x(ad,`getEnumerableKeys`);function od(e){for(var t=[],n=Object.getOwnPropertySymbols(e),r=0;r<n.length;r+=1){var i=n[r];Object.getOwnPropertyDescriptor(e,i).enumerable&&t.push(i)}return t}x(od,`getEnumerableSymbols`);function sd(e,t,n,r){var i=n.length;if(i===0)return!0;for(var a=0;a<i;a+=1)if(xu(e[n[a]],t[n[a]],r)===!1)return!1;return!0}x(sd,`keysEqual`);function cd(e,t,n){var r=ad(e),i=ad(t),a=od(e),o=od(t);if(r=r.concat(a),i=i.concat(o),r.length&&r.length===i.length)return ed(ud(r).sort(),ud(i).sort())!==!1&&sd(e,t,r,n);var s=rd(e),c=rd(t);return s.length&&s.length===c.length?(s.sort(),c.sort(),ed(s,c,n)):r.length===0&&s.length===0&&i.length===0&&c.length===0}x(cd,`objectEqual`);function ld(e){return typeof e!=`object`||!e}x(ld,`isPrimitive`);function ud(e){return e.map(x(function(e){return typeof e==`symbol`?e.toString():e},`mapSymbol`))}x(ud,`mapSymbols`);function dd(e,t){return e!=null&&t in Object(e)}x(dd,`hasProperty`);function fd(e){return e.replace(/([^\\])\[/g,`$1.[`).match(/(\\\.|[^.]+?)+/g).map(e=>{if(e===`constructor`||e===`__proto__`||e===`prototype`)return{};let t=/^\[(\d+)\]$/.exec(e);return t?{i:parseFloat(t[1])}:{p:e.replace(/\\([.[\]])/g,`$1`)}})}x(fd,`parsePath`);function pd(e,t,n){let r=e,i=null;n=n===void 0?t.length:n;for(let e=0;e<n;e++){let a=t[e];r&&(r=a.p===void 0?r[a.i]:r[a.p],e===n-1&&(i=r))}return i}x(pd,`internalGetPathValue`);function md(e,t){let n=fd(t),r=n[n.length-1],i={parent:n.length>1?pd(e,n,n.length-1):e,name:r.p||r.i,value:pd(e,n)};return i.exists=dd(i.parent,i.name),i}x(md,`getPathInfo`);var hd=class e{constructor(t,n,r,i){return ec(this,`__flags`,{}),S(this,`ssfi`,r||e),S(this,`lockSsfi`,i),S(this,`object`,t),S(this,`message`,n),S(this,`eql`,du.deepEqual||bu),Td(this)}static get includeStack(){return console.warn(`Assertion.includeStack is deprecated, use chai.config.includeStack instead.`),du.includeStack}static set includeStack(e){console.warn(`Assertion.includeStack is deprecated, use chai.config.includeStack instead.`),du.includeStack=e}static get showDiff(){return console.warn(`Assertion.showDiff is deprecated, use chai.config.showDiff instead.`),du.showDiff}static set showDiff(e){console.warn(`Assertion.showDiff is deprecated, use chai.config.showDiff instead.`),du.showDiff=e}static addProperty(e,t){bd(this.prototype,e,t)}static addMethod(e,t){ef(this.prototype,e,t)}static addChainableMethod(e,t,n){df(this.prototype,e,t,n)}static overwriteProperty(e,t){tf(this.prototype,e,t)}static overwriteMethod(e,t){nf(this.prototype,e,t)}static overwriteChainableMethod(e,t,n){ff(this.prototype,e,t,n)}assert(e,t,n,r,i,a){let o=uc(this,arguments);if(!1!==a&&(a=!0),r===void 0&&i===void 0&&(a=!1),!0!==du.showDiff&&(a=!1),!o){t=pu(this,arguments);let e={actual:mc(this,arguments),expected:r,showDiff:a},n=vf(this,arguments);throw n&&(e.operator=n),new w(t,e,du.includeStack?this.assert:S(this,`ssfi`))}}get _obj(){return S(this,`object`)}set _obj(e){S(this,`object`,e)}};x(hd,`Assertion`);var E=hd,gd=new EventTarget,_d=class extends Event{constructor(e,t,n){super(e),this.name=String(t),this.fn=n}};x(_d,`PluginEvent`);var vd=_d;function yd(){return du.useProxy&&typeof Proxy<`u`&&typeof Reflect<`u`}x(yd,`isProxyEnabled`);function bd(e,t,n){n=n===void 0?function(){}:n,Object.defineProperty(e,t,{get:x(function e(){!yd()&&!S(this,`lockSsfi`)&&S(this,`ssfi`,e);let t=n.call(this);if(t!==void 0)return t;let r=new E;return mu(this,r),r},`propertyGetter`),configurable:!0}),gd.dispatchEvent(new vd(`addProperty`,t,n))}x(bd,`addProperty`);var xd=Object.getOwnPropertyDescriptor(function(){},`length`);function Sd(e,t,n){return xd?.configurable&&Object.defineProperty(e,"length",{get:x(function(){throw Error(n?`Invalid Chai property: `+t+`.length. Due to a compatibility issue, "length" cannot directly follow "`+t+`". Use "`+t+`.lengthOf" instead.`:`Invalid Chai property: `+t+`.length. See docs for proper usage of "`+t+`".`)},`get`)}),e}x(Sd,`addLengthGuard`);function Cd(e){let t=Object.getOwnPropertyNames(e);function n(e){t.indexOf(e)===-1&&t.push(e)}x(n,`addProperty`);let r=Object.getPrototypeOf(e);for(;r!==null;)Object.getOwnPropertyNames(r).forEach(n),r=Object.getPrototypeOf(r);return t}x(Cd,`getProperties`);var wd=[`__flags`,`__methods`,`_obj`,`assert`];function Td(e,t){return yd()?new Proxy(e,{get:x(function e(n,r){if(typeof r==`string`&&du.proxyExcludedKeys.indexOf(r)===-1&&!Reflect.has(n,r)){if(t)throw Error(`Invalid Chai property: `+String(t)+`.`+r+`. See docs for proper usage of "`+String(t)+`".`);let e=null,i=4;throw Cd(n).forEach(function(t){if(!Object.prototype.hasOwnProperty(t)&&wd.indexOf(t)===-1){let n=Ed(r,t,i);n<i&&(e=t,i=n)}}),Error(e===null?`Invalid Chai property: `+r:`Invalid Chai property: `+r+`. Did you mean "`+e+`"?`)}return wd.indexOf(r)===-1&&!S(n,`lockSsfi`)&&S(n,`ssfi`,e),Reflect.get(n,r)},`proxyGetter`)}):e}x(Td,`proxify`);function Ed(e,t,n){if(Math.abs(e.length-t.length)>=n)return n;let r=[];for(let n=0;n<=e.length;n++)r[n]=Array(t.length+1).fill(0),r[n][0]=n;for(let e=0;e<t.length;e++)r[0][e]=e;for(let i=1;i<=e.length;i++){let a=e.charCodeAt(i-1);for(let e=1;e<=t.length;e++)Math.abs(i-e)>=n?r[i][e]=n:r[i][e]=Math.min(r[i-1][e]+1,r[i][e-1]+1,r[i-1][e-1]+(a===t.charCodeAt(e-1)?0:1))}return r[e.length][t.length]}x(Ed,`stringDistanceCapped`);function ef(e,t,n){let r=x(function(){S(this,`lockSsfi`)||S(this,`ssfi`,r);let e=n.apply(this,arguments);if(e!==void 0)return e;let t=new E;return mu(this,t),t},`methodWrapper`);Sd(r,t,!1),e[t]=Td(r,t),gd.dispatchEvent(new vd(`addMethod`,t,n))}x(ef,`addMethod`);function tf(e,t,n){let r=Object.getOwnPropertyDescriptor(e,t),i=x(function(){},`_super`);r&&typeof r.get==`function`&&(i=r.get),Object.defineProperty(e,t,{get:x(function e(){!yd()&&!S(this,`lockSsfi`)&&S(this,`ssfi`,e);let t=S(this,`lockSsfi`);S(this,`lockSsfi`,!0);let r=n(i).call(this);if(S(this,`lockSsfi`,t),r!==void 0)return r;let a=new E;return mu(this,a),a},`overwritingPropertyGetter`),configurable:!0})}x(tf,`overwriteProperty`);function nf(e,t,n){let r=e[t],i=x(function(){throw Error(String(t)+` is not a function`)},`_super`);r&&typeof r==`function`&&(i=r);function a(){S(this,`lockSsfi`)||S(this,`ssfi`,a);let e=S(this,`lockSsfi`);S(this,`lockSsfi`,!0);let t=n(i).apply(this,arguments);if(S(this,`lockSsfi`,e),t!==void 0)return t;let r=new E;return mu(this,r),r}x(a,`overwritingMethodWrapper`),Sd(a,String(t),!1),e[t]=Td(a,t)}x(nf,`overwriteMethod`);var rf=typeof Object.setPrototypeOf==`function`,af=x(function(){},`testFn`),of=Object.getOwnPropertyNames(af).filter(function(e){let t=Object.getOwnPropertyDescriptor(af,e);return typeof t!=`object`||!t.configurable}),sf=Function.prototype.call,cf=Function.prototype.apply,lf=class extends vd{constructor(e,t,n,r){super(e,t,n),this.chainingBehavior=r}};x(lf,`PluginAddChainableMethodEvent`);var uf=lf;function df(e,t,n,r){let i=e;typeof r!=`function`&&(r=x(function(){},`chainingBehavior`));let a={method:n,chainingBehavior:r};i.__methods||={},i.__methods[t]=a,Object.defineProperty(e,t,{get:x(function(){a.chainingBehavior.call(this);function n(...e){S(this,`lockSsfi`)||S(this,`ssfi`,n);let t=a.method.apply(this,e);if(t!==void 0)return t;let r=new E;return mu(this,r),r}if(x(n,`chainableMethodWrapper`),Sd(n,t,!0),rf){let e=Object.create(this);e.call=sf,e.apply=cf,Object.setPrototypeOf(n,e)}else Object.getOwnPropertyNames(e).forEach(function(t){if(of.indexOf(t)!==-1)return;let r=Object.getOwnPropertyDescriptor(e,t);r&&Object.defineProperty(n,t,r)});return mu(this,n),Td(n)},`chainableMethodGetter`),configurable:!0}),gd.dispatchEvent(new uf(`addChainableMethod`,t,n,r))}x(df,`addChainableMethod`);function ff(e,t,n,r){let i=e.__methods[t],a=i.chainingBehavior;i.chainingBehavior=x(function(){let e=r(a).call(this);if(e!==void 0)return e;let t=new E;return mu(this,t),t},`overwritingChainableMethodGetter`);let o=i.method;i.method=x(function(){let e=n(o).apply(this,arguments);if(e!==void 0)return e;let t=new E;return mu(this,t),t},`overwritingChainableMethodWrapper`)}x(ff,`overwriteChainableMethod`);function pf(e,t){return T(e)<T(t)?-1:1}x(pf,`compareByInspect`);function mf(e){return typeof Object.getOwnPropertySymbols==`function`?Object.getOwnPropertySymbols(e).filter(function(t){return Object.getOwnPropertyDescriptor(e,t)?.enumerable}):[]}x(mf,`getOwnEnumerablePropertySymbols`);function hf(e){return Object.keys(e).concat(mf(e))}x(hf,`getOwnEnumerableProperties`);var gf=Number.isNaN;function _f(e){let t=C(e);return[`Array`,`Object`,`Function`].indexOf(t)!==-1}x(_f,`isObjectType`);function vf(e,t){let n=S(e,`operator`),r=S(e,`negate`),i=t[3],a=r?t[2]:t[1];if(n)return String(n);if(typeof a==`function`&&(a=a()),!(a||=``))return;let o=String(a);if(/\shave\s/.test(o))return;let s=_f(i);return/\snot\s/.test(o)?s?`notDeepStrictEqual`:`notStrictEqual`:s?`deepStrictEqual`:`strictEqual`}x(vf,`getOperator`);function yf(e){return e.name}x(yf,`getName`);function bf(e){return Object.prototype.toString.call(e)===`[object RegExp]`}x(bf,`isRegExp`);function xf(e){return[`Number`,`BigInt`].includes(C(e))}x(xf,`isNumeric`);var{flag:D}=tc;[`to`,`be`,`been`,`is`,`and`,`has`,`have`,`with`,`that`,`which`,`at`,`of`,`same`,`but`,`does`,`still`,`also`].forEach(function(e){E.addProperty(e)}),E.addProperty(`not`,function(){D(this,`negate`,!0)}),E.addProperty(`deep`,function(){D(this,`deep`,!0)}),E.addProperty(`nested`,function(){D(this,`nested`,!0)}),E.addProperty(`own`,function(){D(this,`own`,!0)}),E.addProperty(`ordered`,function(){D(this,`ordered`,!0)}),E.addProperty(`any`,function(){D(this,`any`,!0),D(this,`all`,!1)}),E.addProperty(`all`,function(){D(this,`all`,!0),D(this,`any`,!1)});var Sf={function:[`function`,`asyncfunction`,`generatorfunction`,`asyncgeneratorfunction`],asyncfunction:[`asyncfunction`,`asyncgeneratorfunction`],generatorfunction:[`generatorfunction`,`asyncgeneratorfunction`],asyncgeneratorfunction:[`asyncgeneratorfunction`]};function Cf(e,t){t&&D(this,`message`,t),e=e.toLowerCase();let n=D(this,`object`),r=~[`a`,`e`,`i`,`o`,`u`].indexOf(e.charAt(0))?`an `:`a `,i=C(n).toLowerCase();Sf.function.includes(e)?this.assert(Sf[e].includes(i),`expected #{this} to be `+r+e,`expected #{this} not to be `+r+e):this.assert(e===i,`expected #{this} to be `+r+e,`expected #{this} not to be `+r+e)}x(Cf,`an`),E.addChainableMethod(`an`,Cf),E.addChainableMethod(`a`,Cf);function wf(e,t){return gf(e)&&gf(t)||e===t}x(wf,`SameValueZero`);function Tf(){D(this,`contains`,!0)}x(Tf,`includeChainingBehavior`);function Ef(e,t){t&&D(this,`message`,t);let n=D(this,`object`),r=C(n).toLowerCase(),i=D(this,`message`),a=D(this,`negate`),o=D(this,`ssfi`),s=D(this,`deep`),c=s?`deep `:``,l=s?D(this,`eql`):wf;i=i?i+`: `:``;let u=!1;switch(r){case`string`:u=n.indexOf(e)!==-1;break;case`weakset`:if(s)throw new w(i+`unable to use .deep.include with WeakSet`,void 0,o);u=n.has(e);break;case`map`:n.forEach(function(t){u||=l(t,e)});break;case`set`:s?n.forEach(function(t){u||=l(t,e)}):u=n.has(e);break;case`array`:u=s?n.some(function(t){return l(t,e)}):n.indexOf(e)!==-1;break;default:{if(e!==Object(e))throw new w(i+`the given combination of arguments (`+r+` and `+C(e).toLowerCase()+`) is invalid for this assertion. You can use an array, a map, an object, a set, a string, or a weakset instead of a `+C(e).toLowerCase(),void 0,o);let t=Object.keys(e),s=null,c=0;if(t.forEach(function(r){let i=new E(n);if(mu(this,i,!0),D(i,`lockSsfi`,!0),!a||t.length===1)i.property(r,e[r]);else try{i.property(r,e[r])}catch(e){if(!nc.compatibleConstructor(e,w))throw e;s===null&&(s=e),c++}},this),a&&t.length>1&&c===t.length)throw s;return}}this.assert(u,`expected #{this} to `+c+`include `+T(e),`expected #{this} to not `+c+`include `+T(e))}x(Ef,`include`),E.addChainableMethod(`include`,Ef,Tf),E.addChainableMethod(`contain`,Ef,Tf),E.addChainableMethod(`contains`,Ef,Tf),E.addChainableMethod(`includes`,Ef,Tf),E.addProperty(`ok`,function(){this.assert(D(this,`object`),`expected #{this} to be truthy`,`expected #{this} to be falsy`)}),E.addProperty(`true`,function(){this.assert(!0===D(this,`object`),`expected #{this} to be true`,`expected #{this} to be false`,!D(this,`negate`))}),E.addProperty(`numeric`,function(){let e=D(this,`object`);this.assert([`Number`,`BigInt`].includes(C(e)),`expected #{this} to be numeric`,`expected #{this} to not be numeric`,!D(this,`negate`))}),E.addProperty(`callable`,function(){let e=D(this,`object`),t=D(this,`ssfi`),n=D(this,`message`),r=n?`${n}: `:``,i=D(this,`negate`),a=i?`${r}expected ${T(e)} not to be a callable function`:`${r}expected ${T(e)} to be a callable function`,o=[`Function`,`AsyncFunction`,`GeneratorFunction`,`AsyncGeneratorFunction`].includes(C(e));if(o&&i||!o&&!i)throw new w(a,void 0,t)}),E.addProperty(`false`,function(){this.assert(!1===D(this,`object`),`expected #{this} to be false`,`expected #{this} to be true`,!!D(this,`negate`))}),E.addProperty(`null`,function(){this.assert(D(this,`object`)===null,`expected #{this} to be null`,`expected #{this} not to be null`)}),E.addProperty(`undefined`,function(){this.assert(D(this,`object`)===void 0,`expected #{this} to be undefined`,`expected #{this} not to be undefined`)}),E.addProperty(`NaN`,function(){this.assert(gf(D(this,`object`)),`expected #{this} to be NaN`,`expected #{this} not to be NaN`)});function ep(){let e=D(this,`object`);this.assert(e!=null,`expected #{this} to exist`,`expected #{this} to not exist`)}x(ep,`assertExist`),E.addProperty(`exist`,ep),E.addProperty(`exists`,ep),E.addProperty(`empty`,function(){let e=D(this,`object`),t=D(this,`ssfi`),n=D(this,`message`),r;switch(n=n?n+`: `:``,C(e).toLowerCase()){case`array`:case`string`:r=e.length;break;case`map`:case`set`:r=e.size;break;case`weakmap`:case`weakset`:throw new w(n+`.empty was passed a weak collection`,void 0,t);case`function`:throw new w((n+`.empty was passed a function `+yf(e)).trim(),void 0,t);default:if(e!==Object(e))throw new w(n+`.empty was passed non-string primitive `+T(e),void 0,t);r=Object.keys(e).length}this.assert(r===0,`expected #{this} to be empty`,`expected #{this} not to be empty`)});function tp(){let e=C(D(this,`object`));this.assert(e===`Arguments`,`expected #{this} to be arguments but got `+e,`expected #{this} to not be arguments`)}x(tp,`checkArguments`),E.addProperty(`arguments`,tp),E.addProperty(`Arguments`,tp);function np(e,t){t&&D(this,`message`,t);let n=D(this,`object`);if(D(this,`deep`)){let t=D(this,`lockSsfi`);D(this,`lockSsfi`,!0),this.eql(e),D(this,`lockSsfi`,t)}else this.assert(e===n,`expected #{this} to equal #{exp}`,`expected #{this} to not equal #{exp}`,e,this._obj,!0)}x(np,`assertEqual`),E.addMethod(`equal`,np),E.addMethod(`equals`,np),E.addMethod(`eq`,np);function rp(e,t){t&&D(this,`message`,t);let n=D(this,`eql`);this.assert(n(e,D(this,`object`)),`expected #{this} to deeply equal #{exp}`,`expected #{this} to not deeply equal #{exp}`,e,this._obj,!0)}x(rp,`assertEql`),E.addMethod(`eql`,rp),E.addMethod(`eqls`,rp);function ip(e,t){t&&D(this,`message`,t);let n=D(this,`object`),r=D(this,`doLength`),i=D(this,`message`),a=i?i+`: `:``,o=D(this,`ssfi`),s=C(n).toLowerCase(),c=C(e).toLowerCase();if(r&&s!==`map`&&s!==`set`&&new E(n,i,o,!0).to.have.property(`length`),!r&&s===`date`&&c!==`date`)throw new w(a+`the argument to above must be a date`,void 0,o);if(!xf(e)&&(r||xf(n)))throw new w(a+`the argument to above must be a number`,void 0,o);if(!r&&s!==`date`&&!xf(n)){let e=s===`string`?`'`+n+`'`:n;throw new w(a+`expected `+e+` to be a number or a date`,void 0,o)}if(r){let t=`length`,r;s===`map`||s===`set`?(t=`size`,r=n.size):r=n.length,this.assert(r>e,`expected #{this} to have a `+t+` above #{exp} but got #{act}`,`expected #{this} to not have a `+t+` above #{exp}`,e,r)}else this.assert(n>e,`expected #{this} to be above #{exp}`,`expected #{this} to be at most #{exp}`,e)}x(ip,`assertAbove`),E.addMethod(`above`,ip),E.addMethod(`gt`,ip),E.addMethod(`greaterThan`,ip);function ap(e,t){t&&D(this,`message`,t);let n=D(this,`object`),r=D(this,`doLength`),i=D(this,`message`),a=i?i+`: `:``,o=D(this,`ssfi`),s=C(n).toLowerCase(),c=C(e).toLowerCase(),l,u=!0;if(r&&s!==`map`&&s!==`set`&&new E(n,i,o,!0).to.have.property(`length`),!r&&s===`date`&&c!==`date`)l=a+`the argument to least must be a date`;else if(!xf(e)&&(r||xf(n)))l=a+`the argument to least must be a number`;else if(!r&&s!==`date`&&!xf(n)){let e=s===`string`?`'`+n+`'`:n;l=a+`expected `+e+` to be a number or a date`}else u=!1;if(u)throw new w(l,void 0,o);if(r){let t=`length`,r;s===`map`||s===`set`?(t=`size`,r=n.size):r=n.length,this.assert(r>=e,`expected #{this} to have a `+t+` at least #{exp} but got #{act}`,`expected #{this} to have a `+t+` below #{exp}`,e,r)}else this.assert(n>=e,`expected #{this} to be at least #{exp}`,`expected #{this} to be below #{exp}`,e)}x(ap,`assertLeast`),E.addMethod(`least`,ap),E.addMethod(`gte`,ap),E.addMethod(`greaterThanOrEqual`,ap);function op(e,t){t&&D(this,`message`,t);let n=D(this,`object`),r=D(this,`doLength`),i=D(this,`message`),a=i?i+`: `:``,o=D(this,`ssfi`),s=C(n).toLowerCase(),c=C(e).toLowerCase(),l,u=!0;if(r&&s!==`map`&&s!==`set`&&new E(n,i,o,!0).to.have.property(`length`),!r&&s===`date`&&c!==`date`)l=a+`the argument to below must be a date`;else if(!xf(e)&&(r||xf(n)))l=a+`the argument to below must be a number`;else if(!r&&s!==`date`&&!xf(n)){let e=s===`string`?`'`+n+`'`:n;l=a+`expected `+e+` to be a number or a date`}else u=!1;if(u)throw new w(l,void 0,o);if(r){let t=`length`,r;s===`map`||s===`set`?(t=`size`,r=n.size):r=n.length,this.assert(r<e,`expected #{this} to have a `+t+` below #{exp} but got #{act}`,`expected #{this} to not have a `+t+` below #{exp}`,e,r)}else this.assert(n<e,`expected #{this} to be below #{exp}`,`expected #{this} to be at least #{exp}`,e)}x(op,`assertBelow`),E.addMethod(`below`,op),E.addMethod(`lt`,op),E.addMethod(`lessThan`,op);function sp(e,t){t&&D(this,`message`,t);let n=D(this,`object`),r=D(this,`doLength`),i=D(this,`message`),a=i?i+`: `:``,o=D(this,`ssfi`),s=C(n).toLowerCase(),c=C(e).toLowerCase(),l,u=!0;if(r&&s!==`map`&&s!==`set`&&new E(n,i,o,!0).to.have.property(`length`),!r&&s===`date`&&c!==`date`)l=a+`the argument to most must be a date`;else if(!xf(e)&&(r||xf(n)))l=a+`the argument to most must be a number`;else if(!r&&s!==`date`&&!xf(n)){let e=s===`string`?`'`+n+`'`:n;l=a+`expected `+e+` to be a number or a date`}else u=!1;if(u)throw new w(l,void 0,o);if(r){let t=`length`,r;s===`map`||s===`set`?(t=`size`,r=n.size):r=n.length,this.assert(r<=e,`expected #{this} to have a `+t+` at most #{exp} but got #{act}`,`expected #{this} to have a `+t+` above #{exp}`,e,r)}else this.assert(n<=e,`expected #{this} to be at most #{exp}`,`expected #{this} to be above #{exp}`,e)}x(sp,`assertMost`),E.addMethod(`most`,sp),E.addMethod(`lte`,sp),E.addMethod(`lessThanOrEqual`,sp),E.addMethod(`within`,function(e,t,n){n&&D(this,`message`,n);let r=D(this,`object`),i=D(this,`doLength`),a=D(this,`message`),o=a?a+`: `:``,s=D(this,`ssfi`),c=C(r).toLowerCase(),l=C(e).toLowerCase(),u=C(t).toLowerCase(),d,f=!0,p=l===`date`&&u===`date`?e.toISOString()+`..`+t.toISOString():e+`..`+t;if(i&&c!==`map`&&c!==`set`&&new E(r,a,s,!0).to.have.property(`length`),!i&&c===`date`&&(l!==`date`||u!==`date`))d=o+`the arguments to within must be dates`;else if((!xf(e)||!xf(t))&&(i||xf(r)))d=o+`the arguments to within must be numbers`;else if(!i&&c!==`date`&&!xf(r)){let e=c===`string`?`'`+r+`'`:r;d=o+`expected `+e+` to be a number or a date`}else f=!1;if(f)throw new w(d,void 0,s);if(i){let n=`length`,i;c===`map`||c===`set`?(n=`size`,i=r.size):i=r.length,this.assert(i>=e&&i<=t,`expected #{this} to have a `+n+` within `+p,`expected #{this} to not have a `+n+` within `+p)}else this.assert(r>=e&&r<=t,`expected #{this} to be within `+p,`expected #{this} to not be within `+p)});function cp(e,t){t&&D(this,`message`,t);let n=D(this,`object`),r=D(this,`ssfi`),i=D(this,`message`),a;try{a=n instanceof e}catch(t){throw t instanceof TypeError?(i=i?i+`: `:``,new w(i+`The instanceof assertion needs a constructor but `+C(e)+` was given.`,void 0,r)):t}let o=yf(e);o??=`an unnamed constructor`,this.assert(a,`expected #{this} to be an instance of `+o,`expected #{this} to not be an instance of `+o)}x(cp,`assertInstanceOf`),E.addMethod(`instanceof`,cp),E.addMethod(`instanceOf`,cp);function lp(e,t,n){n&&D(this,`message`,n);let r=D(this,`nested`),i=D(this,`own`),a=D(this,`message`),o=D(this,`object`),s=D(this,`ssfi`),c=typeof e;if(a=a?a+`: `:``,r){if(c!==`string`)throw new w(a+`the argument to property must be a string when using nested syntax`,void 0,s)}else if(c!==`string`&&c!==`number`&&c!==`symbol`)throw new w(a+`the argument to property must be a string, number, or symbol`,void 0,s);if(r&&i)throw new w(a+`The "nested" and "own" flags cannot be combined.`,void 0,s);if(o==null)throw new w(a+`Target cannot be null or undefined.`,void 0,s);let l=D(this,`deep`),u=D(this,`negate`),d=r?md(o,e):null,f=r?d.value:o[e],p=l?D(this,`eql`):(e,t)=>e===t,m=``,h;l&&(m+=`deep `),i&&(m+=`own `),r&&(m+=`nested `),m+=`property `,h=i?Object.prototype.hasOwnProperty.call(o,e):r?d.exists:dd(o,e),u&&arguments.length!==1||this.assert(h,`expected #{this} to have `+m+T(e),`expected #{this} to not have `+m+T(e)),arguments.length>1&&this.assert(h&&p(t,f),`expected #{this} to have `+m+T(e)+` of #{exp}, but got #{act}`,`expected #{this} to not have `+m+T(e)+` of #{act}`,t,f),D(this,`object`,f)}x(lp,`assertProperty`),E.addMethod(`property`,lp);function up(e,t,n){D(this,`own`,!0),lp.apply(this,arguments)}x(up,`assertOwnProperty`),E.addMethod(`ownProperty`,up),E.addMethod(`haveOwnProperty`,up);function dp(e,t,n){typeof t==`string`&&(n=t,t=null),n&&D(this,`message`,n);let r=D(this,`object`),i=Object.getOwnPropertyDescriptor(Object(r),e),a=D(this,`eql`);i&&t?this.assert(a(t,i),`expected the own property descriptor for `+T(e)+` on #{this} to match `+T(t)+`, got `+T(i),`expected the own property descriptor for `+T(e)+` on #{this} to not match `+T(t),t,i,!0):this.assert(i,`expected #{this} to have an own property descriptor for `+T(e),`expected #{this} to not have an own property descriptor for `+T(e)),D(this,`object`,i)}x(dp,`assertOwnPropertyDescriptor`),E.addMethod(`ownPropertyDescriptor`,dp),E.addMethod(`haveOwnPropertyDescriptor`,dp);function fp(){D(this,`doLength`,!0)}x(fp,`assertLengthChain`);function pp(e,t){t&&D(this,`message`,t);let n=D(this,`object`),r=C(n).toLowerCase(),i=D(this,`message`),a=D(this,`ssfi`),o=`length`,s;switch(r){case`map`:case`set`:o=`size`,s=n.size;break;default:new E(n,i,a,!0).to.have.property(`length`),s=n.length}this.assert(s==e,`expected #{this} to have a `+o+` of #{exp} but got #{act}`,`expected #{this} to not have a `+o+` of #{act}`,e,s)}x(pp,`assertLength`),E.addChainableMethod(`length`,pp,fp),E.addChainableMethod(`lengthOf`,pp,fp);function mp(e,t){t&&D(this,`message`,t);let n=D(this,`object`);this.assert(e.exec(n),`expected #{this} to match `+e,`expected #{this} not to match `+e)}x(mp,`assertMatch`),E.addMethod(`match`,mp),E.addMethod(`matches`,mp),E.addMethod(`string`,function(e,t){t&&D(this,`message`,t);let n=D(this,`object`);new E(n,D(this,`message`),D(this,`ssfi`),!0).is.a(`string`),this.assert(~n.indexOf(e),`expected #{this} to contain `+T(e),`expected #{this} to not contain `+T(e))});function hp(e){let t=D(this,`object`),n=C(t),r=C(e),i=D(this,`ssfi`),a=D(this,`deep`),o,s=``,c,l=!0,u=D(this,`message`);u=u?u+`: `:``;let d=u+`when testing keys against an object or an array you must give a single Array|Object|String argument or multiple String arguments`;if(n===`Map`||n===`Set`)s=a?`deeply `:``,c=[],t.forEach(function(e,t){c.push(t)}),r!==`Array`&&(e=Array.prototype.slice.call(arguments));else{switch(c=hf(t),r){case`Array`:if(arguments.length>1)throw new w(d,void 0,i);break;case`Object`:if(arguments.length>1)throw new w(d,void 0,i);e=Object.keys(e);break;default:e=Array.prototype.slice.call(arguments)}e=e.map(function(e){return typeof e==`symbol`?e:String(e)})}if(!e.length)throw new w(u+`keys required`,void 0,i);let f=e.length,p=D(this,`any`),m=D(this,`all`),h=e,g=a?D(this,`eql`):(e,t)=>e===t;!p&&!m&&(m=!0);let ee=[...new Set(h)];if(p&&(l=ee.some(function(e){return c.some(function(t){return g(e,t)})})),m&&(l=ee.every(function(e){return c.some(function(t){return g(e,t)})}),D(this,`contains`)||(l&&=ee.length==c.length)),f>1){e=e.map(function(e){return T(e)});let t=e.pop();m&&(o=e.join(`, `)+`, and `+t),p&&(o=e.join(`, `)+`, or `+t)}else o=T(e[0]);o=(f>1?`keys `:`key `)+o,o=(D(this,`contains`)?`contain `:`have `)+o,this.assert(l,`expected #{this} to `+s+o,`expected #{this} to not `+s+o,h.slice(0).sort(pf),c.sort(pf),!0)}x(hp,`assertKeys`),E.addMethod(`keys`,hp),E.addMethod(`key`,hp);function gp(e,t,n){n&&D(this,`message`,n);let r=D(this,`object`),i=D(this,`ssfi`),a=D(this,`message`),o=D(this,`negate`)||!1;new E(r,a,i,!0).is.a(`function`),(bf(e)||typeof e==`string`)&&(t=e,e=null);let s,c=!1;try{r()}catch(e){c=!0,s=e}let l=e===void 0&&t===void 0,u=!!(e&&t),d=!1,f=!1;if(l||!l&&!o){let t=`an error`;e instanceof Error?t=`#{exp}`:e&&(t=nc.getConstructorName(e));let n=s;if(s instanceof Error)n=s.toString();else if(typeof s==`string`)n=s;else if(s&&(typeof s==`object`||typeof s==`function`))try{n=nc.getConstructorName(s)}catch{}this.assert(c,`expected #{this} to throw `+t,`expected #{this} to not throw an error but #{act} was thrown`,e&&e.toString(),n)}if(e&&s&&(e instanceof Error&&nc.compatibleInstance(s,e)===o&&(u&&o?d=!0:this.assert(o,`expected #{this} to throw #{exp} but #{act} was thrown`,`expected #{this} to not throw #{exp}`+(s&&!o?` but #{act} was thrown`:``),e.toString(),s.toString())),nc.compatibleConstructor(s,e)===o&&(u&&o?d=!0:this.assert(o,`expected #{this} to throw #{exp} but #{act} was thrown`,`expected #{this} to not throw #{exp}`+(s?` but #{act} was thrown`:``),e instanceof Error?e.toString():e&&nc.getConstructorName(e),s instanceof Error?s.toString():s&&nc.getConstructorName(s)))),s&&t!=null){let e=`including`;bf(t)&&(e=`matching`),nc.compatibleMessage(s,t)===o&&(u&&o?f=!0:this.assert(o,`expected #{this} to throw error `+e+` #{exp} but got #{act}`,`expected #{this} to throw error not `+e+` #{exp}`,t,nc.getMessage(s)))}d&&f&&this.assert(o,`expected #{this} to throw #{exp} but #{act} was thrown`,`expected #{this} to not throw #{exp}`+(s?` but #{act} was thrown`:``),e instanceof Error?e.toString():e&&nc.getConstructorName(e),s instanceof Error?s.toString():s&&nc.getConstructorName(s)),D(this,`object`,s)}x(gp,`assertThrows`),E.addMethod(`throw`,gp),E.addMethod(`throws`,gp),E.addMethod(`Throw`,gp);function _p(e,t){t&&D(this,`message`,t);let n=D(this,`object`),r=D(this,`itself`),i=typeof n==`function`&&!r?n.prototype[e]:n[e];this.assert(typeof i==`function`,`expected #{this} to respond to `+T(e),`expected #{this} to not respond to `+T(e))}x(_p,`respondTo`),E.addMethod(`respondTo`,_p),E.addMethod(`respondsTo`,_p),E.addProperty(`itself`,function(){D(this,`itself`,!0)});function vp(e,t){t&&D(this,`message`,t);let n=e(D(this,`object`));this.assert(n,`expected #{this} to satisfy `+fu(e),`expected #{this} to not satisfy`+fu(e),!D(this,`negate`),n)}x(vp,`satisfy`),E.addMethod(`satisfy`,vp),E.addMethod(`satisfies`,vp);function yp(e,t,n){n&&D(this,`message`,n);let r=D(this,`object`),i=D(this,`message`),a=D(this,`ssfi`);new E(r,i,a,!0).is.numeric;let o="A `delta` value is required for `closeTo`";if(t==null||(new E(t,i,a,!0).is.numeric,o="A `expected` value is required for `closeTo`",e==null))throw new w(i?`${i}: ${o}`:o,void 0,a);new E(e,i,a,!0).is.numeric;let s=x(e=>e<0?-e:e,`abs`),c=x(e=>parseFloat(parseFloat(e).toPrecision(12)),`strip`);this.assert(c(s(r-e))<=t,`expected #{this} to be close to `+e+` +/- `+t,`expected #{this} not to be close to `+e+` +/- `+t)}x(yp,`closeTo`),E.addMethod(`closeTo`,yp),E.addMethod(`approximately`,yp);function bp(e,t,n,r,i){let a=Array.from(t),o=Array.from(e);if(!r){if(o.length!==a.length)return!1;a=a.slice()}return o.every(function(e,t){if(i)return n?n(e,a[t]):e===a[t];if(!n){let t=a.indexOf(e);return t!==-1&&(r||a.splice(t,1),!0)}return a.some(function(t,i){return n(e,t)?(r||a.splice(i,1),!0):!1})})}x(bp,`isSubsetOf`),E.addMethod(`members`,function(e,t){t&&D(this,`message`,t);let n=D(this,`object`),r=D(this,`message`),i=D(this,`ssfi`);new E(n,r,i,!0).to.be.iterable,new E(e,r,i,!0).to.be.iterable;let a=D(this,`contains`),o=D(this,`ordered`),s,c,l;a?(s=o?`an ordered superset`:`a superset`,c=`expected #{this} to be `+s+` of #{exp}`,l=`expected #{this} to not be `+s+` of #{exp}`):(s=o?`ordered members`:`members`,c=`expected #{this} to have the same `+s+` as #{exp}`,l=`expected #{this} to not have the same `+s+` as #{exp}`);let u=D(this,`deep`)?D(this,`eql`):void 0;this.assert(bp(e,n,u,a,o),c,l,e,n,!0)}),E.addProperty(`iterable`,function(e){e&&D(this,`message`,e);let t=D(this,`object`);this.assert(t!=null&&typeof t[Symbol.iterator]==`function`,`expected #{this} to be an iterable`,`expected #{this} to not be an iterable`,t)});function xp(e,t){t&&D(this,`message`,t);let n=D(this,`object`),r=D(this,`message`),i=D(this,`ssfi`),a=D(this,`contains`),o=D(this,`deep`),s=D(this,`eql`);new E(e,r,i,!0).to.be.an(`array`),a?this.assert(e.some(function(e){return n.indexOf(e)>-1||o&&Array.isArray(n)&&n.some(function(t){return s(t,e)})}),`expected #{this} to `+(o?`deeply `:``)+`contain one of #{exp}`,`expected #{this} to not `+(o?`deeply `:``)+`contain one of #{exp}`,e,n):o?this.assert(e.some(function(e){return s(n,e)}),`expected #{this} to deeply equal one of #{exp}`,`expected #{this} to not deeply equal one of #{exp}`,e,n):this.assert(e.indexOf(n)>-1,`expected #{this} to be one of #{exp}`,`expected #{this} to not be one of #{exp}`,e,n)}x(xp,`oneOf`),E.addMethod(`oneOf`,xp);function Sp(e,t,n){n&&D(this,`message`,n);let r=D(this,`object`),i=D(this,`message`),a=D(this,`ssfi`),o;new E(r,i,a,!0).is.a(`function`),t==null?(new E(e,i,a,!0).is.a(`function`),o=e()):(new E(e,i,a,!0).to.have.property(t),o=e[t]),r();let s=t==null?e():e[t],c=t==null?o:`.`+t;D(this,`deltaMsgObj`,c),D(this,`initialDeltaValue`,o),D(this,`finalDeltaValue`,s),D(this,`deltaBehavior`,`change`),D(this,`realDelta`,s!==o),this.assert(o!==s,`expected `+c+` to change`,`expected `+c+` to not change`)}x(Sp,`assertChanges`),E.addMethod(`change`,Sp),E.addMethod(`changes`,Sp);function Cp(e,t,n){n&&D(this,`message`,n);let r=D(this,`object`),i=D(this,`message`),a=D(this,`ssfi`),o;new E(r,i,a,!0).is.a(`function`),t==null?(new E(e,i,a,!0).is.a(`function`),o=e()):(new E(e,i,a,!0).to.have.property(t),o=e[t]),new E(o,i,a,!0).is.a(`number`),r();let s=t==null?e():e[t],c=t==null?o:`.`+t;D(this,`deltaMsgObj`,c),D(this,`initialDeltaValue`,o),D(this,`finalDeltaValue`,s),D(this,`deltaBehavior`,`increase`),D(this,`realDelta`,s-o),this.assert(s-o>0,`expected `+c+` to increase`,`expected `+c+` to not increase`)}x(Cp,`assertIncreases`),E.addMethod(`increase`,Cp),E.addMethod(`increases`,Cp);function wp(e,t,n){n&&D(this,`message`,n);let r=D(this,`object`),i=D(this,`message`),a=D(this,`ssfi`),o;new E(r,i,a,!0).is.a(`function`),t==null?(new E(e,i,a,!0).is.a(`function`),o=e()):(new E(e,i,a,!0).to.have.property(t),o=e[t]),new E(o,i,a,!0).is.a(`number`),r();let s=t==null?e():e[t],c=t==null?o:`.`+t;D(this,`deltaMsgObj`,c),D(this,`initialDeltaValue`,o),D(this,`finalDeltaValue`,s),D(this,`deltaBehavior`,`decrease`),D(this,`realDelta`,o-s),this.assert(s-o<0,`expected `+c+` to decrease`,`expected `+c+` to not decrease`)}x(wp,`assertDecreases`),E.addMethod(`decrease`,wp),E.addMethod(`decreases`,wp);function Tp(e,t){t&&D(this,`message`,t);let n=D(this,`deltaMsgObj`),r=D(this,`initialDeltaValue`),i=D(this,`finalDeltaValue`),a=D(this,`deltaBehavior`),o=D(this,`realDelta`),s;s=a===`change`?Math.abs(i-r)===Math.abs(e):o===Math.abs(e),this.assert(s,`expected `+n+` to `+a+` by `+e,`expected `+n+` to not `+a+` by `+e)}x(Tp,`assertDelta`),E.addMethod(`by`,Tp),E.addProperty(`extensible`,function(){let e=D(this,`object`),t=e===Object(e)&&Object.isExtensible(e);this.assert(t,`expected #{this} to be extensible`,`expected #{this} to not be extensible`)}),E.addProperty(`sealed`,function(){let e=D(this,`object`),t=e!==Object(e)||Object.isSealed(e);this.assert(t,`expected #{this} to be sealed`,`expected #{this} to not be sealed`)}),E.addProperty(`frozen`,function(){let e=D(this,`object`),t=e!==Object(e)||Object.isFrozen(e);this.assert(t,`expected #{this} to be frozen`,`expected #{this} to not be frozen`)}),E.addProperty(`finite`,function(e){let t=D(this,`object`);this.assert(typeof t==`number`&&isFinite(t),`expected #{this} to be a finite number`,`expected #{this} to not be a finite number`)});function Ep(e,t){return e===t?!0:typeof t==typeof e?typeof e!=`object`||!e?e===t:t?Array.isArray(e)?Array.isArray(t)?e.every(function(e){return t.some(function(t){return Ep(e,t)})}):!1:e instanceof Date?t instanceof Date&&e.getTime()===t.getTime():Object.keys(e).every(function(n){let r=e[n],i=t[n];return typeof r==`object`&&r&&i!==null?Ep(r,i):typeof r==`function`?r(i):i===r}):!1:!1}x(Ep,`compareSubset`),E.addMethod(`containSubset`,function(e){let t=S(this,`object`),n=du.showDiff;this.assert(Ep(e,t),`expected #{act} to contain subset #{exp}`,`expected #{act} to not contain subset #{exp}`,e,t,n)});function em(e,t){return new E(e,t)}x(em,`expect`),em.fail=function(e,t,n,r){let i=n;throw arguments.length<2&&(i=e,e=void 0),new w(i||`expect.fail()`,{actual:e,expected:t,operator:r},em.fail)};var tm={};Es(tm,{Should:()=>im,should:()=>rm});function nm(){function e(){return this instanceof String||this instanceof Number||this instanceof Boolean||typeof Symbol==`function`&&this instanceof Symbol||typeof BigInt==`function`&&this instanceof BigInt?new E(this.valueOf(),null,e):new E(this,null,e)}x(e,`shouldGetter`);function t(e){Object.defineProperty(this,"should",{value:e,enumerable:!0,configurable:!0,writable:!0})}x(t,`shouldSetter`),Object.defineProperty(Object.prototype,"should",{set:t,get:e,configurable:!0});let n={};return n.fail=function(e,t,r,i){throw arguments.length<2&&(r=e,e=void 0),r||=`should.fail()`,new w(r,{actual:e,expected:t,operator:i},n.fail)},n.equal=function(e,t,n){new E(e,n).to.equal(t)},n.Throw=function(e,t,n,r){new E(e,r).to.Throw(t,n)},n.exist=function(e,t){new E(e,t).to.exist},n.not={},n.not.equal=function(e,t,n){new E(e,n).to.not.equal(t)},n.not.Throw=function(e,t,n,r){new E(e,r).to.not.Throw(t,n)},n.not.exist=function(e,t){new E(e,t).to.not.exist},n.throw=n.Throw,n.not.throw=n.not.Throw,n}x(nm,`loadShould`);var rm=nm,im=nm;function O(e,t){new E(null,null,O,!0).assert(e,t,`[ negation message unavailable ]`)}x(O,`assert`),O.fail=function(e,t,n,r){throw arguments.length<2&&(n=e,e=void 0),n||=`assert.fail()`,new w(n,{actual:e,expected:t,operator:r},O.fail)},O.isOk=function(e,t){new E(e,t,O.isOk,!0).is.ok},O.isNotOk=function(e,t){new E(e,t,O.isNotOk,!0).is.not.ok},O.equal=function(e,t,n){let r=new E(e,n,O.equal,!0);r.assert(t==S(r,`object`),`expected #{this} to equal #{exp}`,`expected #{this} to not equal #{act}`,t,e,!0)},O.notEqual=function(e,t,n){let r=new E(e,n,O.notEqual,!0);r.assert(t!=S(r,`object`),`expected #{this} to not equal #{exp}`,`expected #{this} to equal #{act}`,t,e,!0)},O.strictEqual=function(e,t,n){new E(e,n,O.strictEqual,!0).to.equal(t)},O.notStrictEqual=function(e,t,n){new E(e,n,O.notStrictEqual,!0).to.not.equal(t)},O.deepEqual=O.deepStrictEqual=function(e,t,n){new E(e,n,O.deepEqual,!0).to.eql(t)},O.notDeepEqual=function(e,t,n){new E(e,n,O.notDeepEqual,!0).to.not.eql(t)},O.isAbove=function(e,t,n){new E(e,n,O.isAbove,!0).to.be.above(t)},O.isAtLeast=function(e,t,n){new E(e,n,O.isAtLeast,!0).to.be.least(t)},O.isBelow=function(e,t,n){new E(e,n,O.isBelow,!0).to.be.below(t)},O.isAtMost=function(e,t,n){new E(e,n,O.isAtMost,!0).to.be.most(t)},O.isTrue=function(e,t){new E(e,t,O.isTrue,!0).is.true},O.isNotTrue=function(e,t){new E(e,t,O.isNotTrue,!0).to.not.equal(!0)},O.isFalse=function(e,t){new E(e,t,O.isFalse,!0).is.false},O.isNotFalse=function(e,t){new E(e,t,O.isNotFalse,!0).to.not.equal(!1)},O.isNull=function(e,t){new E(e,t,O.isNull,!0).to.equal(null)},O.isNotNull=function(e,t){new E(e,t,O.isNotNull,!0).to.not.equal(null)},O.isNaN=function(e,t){new E(e,t,O.isNaN,!0).to.be.NaN},O.isNotNaN=function(e,t){new E(e,t,O.isNotNaN,!0).not.to.be.NaN},O.exists=function(e,t){new E(e,t,O.exists,!0).to.exist},O.notExists=function(e,t){new E(e,t,O.notExists,!0).to.not.exist},O.isUndefined=function(e,t){new E(e,t,O.isUndefined,!0).to.equal(void 0)},O.isDefined=function(e,t){new E(e,t,O.isDefined,!0).to.not.equal(void 0)},O.isCallable=function(e,t){new E(e,t,O.isCallable,!0).is.callable},O.isNotCallable=function(e,t){new E(e,t,O.isNotCallable,!0).is.not.callable},O.isObject=function(e,t){new E(e,t,O.isObject,!0).to.be.a(`object`)},O.isNotObject=function(e,t){new E(e,t,O.isNotObject,!0).to.not.be.a(`object`)},O.isArray=function(e,t){new E(e,t,O.isArray,!0).to.be.an(`array`)},O.isNotArray=function(e,t){new E(e,t,O.isNotArray,!0).to.not.be.an(`array`)},O.isString=function(e,t){new E(e,t,O.isString,!0).to.be.a(`string`)},O.isNotString=function(e,t){new E(e,t,O.isNotString,!0).to.not.be.a(`string`)},O.isNumber=function(e,t){new E(e,t,O.isNumber,!0).to.be.a(`number`)},O.isNotNumber=function(e,t){new E(e,t,O.isNotNumber,!0).to.not.be.a(`number`)},O.isNumeric=function(e,t){new E(e,t,O.isNumeric,!0).is.numeric},O.isNotNumeric=function(e,t){new E(e,t,O.isNotNumeric,!0).is.not.numeric},O.isFinite=function(e,t){new E(e,t,O.isFinite,!0).to.be.finite},O.isBoolean=function(e,t){new E(e,t,O.isBoolean,!0).to.be.a(`boolean`)},O.isNotBoolean=function(e,t){new E(e,t,O.isNotBoolean,!0).to.not.be.a(`boolean`)},O.typeOf=function(e,t,n){new E(e,n,O.typeOf,!0).to.be.a(t)},O.notTypeOf=function(e,t,n){new E(e,n,O.notTypeOf,!0).to.not.be.a(t)},O.instanceOf=function(e,t,n){new E(e,n,O.instanceOf,!0).to.be.instanceOf(t)},O.notInstanceOf=function(e,t,n){new E(e,n,O.notInstanceOf,!0).to.not.be.instanceOf(t)},O.include=function(e,t,n){new E(e,n,O.include,!0).include(t)},O.notInclude=function(e,t,n){new E(e,n,O.notInclude,!0).not.include(t)},O.deepInclude=function(e,t,n){new E(e,n,O.deepInclude,!0).deep.include(t)},O.notDeepInclude=function(e,t,n){new E(e,n,O.notDeepInclude,!0).not.deep.include(t)},O.nestedInclude=function(e,t,n){new E(e,n,O.nestedInclude,!0).nested.include(t)},O.notNestedInclude=function(e,t,n){new E(e,n,O.notNestedInclude,!0).not.nested.include(t)},O.deepNestedInclude=function(e,t,n){new E(e,n,O.deepNestedInclude,!0).deep.nested.include(t)},O.notDeepNestedInclude=function(e,t,n){new E(e,n,O.notDeepNestedInclude,!0).not.deep.nested.include(t)},O.ownInclude=function(e,t,n){new E(e,n,O.ownInclude,!0).own.include(t)},O.notOwnInclude=function(e,t,n){new E(e,n,O.notOwnInclude,!0).not.own.include(t)},O.deepOwnInclude=function(e,t,n){new E(e,n,O.deepOwnInclude,!0).deep.own.include(t)},O.notDeepOwnInclude=function(e,t,n){new E(e,n,O.notDeepOwnInclude,!0).not.deep.own.include(t)},O.match=function(e,t,n){new E(e,n,O.match,!0).to.match(t)},O.notMatch=function(e,t,n){new E(e,n,O.notMatch,!0).to.not.match(t)},O.property=function(e,t,n){new E(e,n,O.property,!0).to.have.property(t)},O.notProperty=function(e,t,n){new E(e,n,O.notProperty,!0).to.not.have.property(t)},O.propertyVal=function(e,t,n,r){new E(e,r,O.propertyVal,!0).to.have.property(t,n)},O.notPropertyVal=function(e,t,n,r){new E(e,r,O.notPropertyVal,!0).to.not.have.property(t,n)},O.deepPropertyVal=function(e,t,n,r){new E(e,r,O.deepPropertyVal,!0).to.have.deep.property(t,n)},O.notDeepPropertyVal=function(e,t,n,r){new E(e,r,O.notDeepPropertyVal,!0).to.not.have.deep.property(t,n)},O.ownProperty=function(e,t,n){new E(e,n,O.ownProperty,!0).to.have.own.property(t)},O.notOwnProperty=function(e,t,n){new E(e,n,O.notOwnProperty,!0).to.not.have.own.property(t)},O.ownPropertyVal=function(e,t,n,r){new E(e,r,O.ownPropertyVal,!0).to.have.own.property(t,n)},O.notOwnPropertyVal=function(e,t,n,r){new E(e,r,O.notOwnPropertyVal,!0).to.not.have.own.property(t,n)},O.deepOwnPropertyVal=function(e,t,n,r){new E(e,r,O.deepOwnPropertyVal,!0).to.have.deep.own.property(t,n)},O.notDeepOwnPropertyVal=function(e,t,n,r){new E(e,r,O.notDeepOwnPropertyVal,!0).to.not.have.deep.own.property(t,n)},O.nestedProperty=function(e,t,n){new E(e,n,O.nestedProperty,!0).to.have.nested.property(t)},O.notNestedProperty=function(e,t,n){new E(e,n,O.notNestedProperty,!0).to.not.have.nested.property(t)},O.nestedPropertyVal=function(e,t,n,r){new E(e,r,O.nestedPropertyVal,!0).to.have.nested.property(t,n)},O.notNestedPropertyVal=function(e,t,n,r){new E(e,r,O.notNestedPropertyVal,!0).to.not.have.nested.property(t,n)},O.deepNestedPropertyVal=function(e,t,n,r){new E(e,r,O.deepNestedPropertyVal,!0).to.have.deep.nested.property(t,n)},O.notDeepNestedPropertyVal=function(e,t,n,r){new E(e,r,O.notDeepNestedPropertyVal,!0).to.not.have.deep.nested.property(t,n)},O.lengthOf=function(e,t,n){new E(e,n,O.lengthOf,!0).to.have.lengthOf(t)},O.hasAnyKeys=function(e,t,n){new E(e,n,O.hasAnyKeys,!0).to.have.any.keys(t)},O.hasAllKeys=function(e,t,n){new E(e,n,O.hasAllKeys,!0).to.have.all.keys(t)},O.containsAllKeys=function(e,t,n){new E(e,n,O.containsAllKeys,!0).to.contain.all.keys(t)},O.doesNotHaveAnyKeys=function(e,t,n){new E(e,n,O.doesNotHaveAnyKeys,!0).to.not.have.any.keys(t)},O.doesNotHaveAllKeys=function(e,t,n){new E(e,n,O.doesNotHaveAllKeys,!0).to.not.have.all.keys(t)},O.hasAnyDeepKeys=function(e,t,n){new E(e,n,O.hasAnyDeepKeys,!0).to.have.any.deep.keys(t)},O.hasAllDeepKeys=function(e,t,n){new E(e,n,O.hasAllDeepKeys,!0).to.have.all.deep.keys(t)},O.containsAllDeepKeys=function(e,t,n){new E(e,n,O.containsAllDeepKeys,!0).to.contain.all.deep.keys(t)},O.doesNotHaveAnyDeepKeys=function(e,t,n){new E(e,n,O.doesNotHaveAnyDeepKeys,!0).to.not.have.any.deep.keys(t)},O.doesNotHaveAllDeepKeys=function(e,t,n){new E(e,n,O.doesNotHaveAllDeepKeys,!0).to.not.have.all.deep.keys(t)},O.throws=function(e,t,n,r){return(typeof t==`string`||t instanceof RegExp)&&(n=t,t=null),S(new E(e,r,O.throws,!0).to.throw(t,n),`object`)},O.doesNotThrow=function(e,t,n,r){(typeof t==`string`||t instanceof RegExp)&&(n=t,t=null),new E(e,r,O.doesNotThrow,!0).to.not.throw(t,n)},O.operator=function(e,t,n,r){let i;switch(t){case`==`:i=e==n;break;case`===`:i=e===n;break;case`>`:i=e>n;break;case`>=`:i=e>=n;break;case`<`:i=e<n;break;case`<=`:i=e<=n;break;case`!=`:i=e!=n;break;case`!==`:i=e!==n;break;default:throw r&&=r+`: `,new w(r+`Invalid operator "`+t+`"`,void 0,O.operator)}let a=new E(i,r,O.operator,!0);a.assert(!0===S(a,`object`),`expected `+T(e)+` to be `+t+` `+T(n),`expected `+T(e)+` to not be `+t+` `+T(n))},O.closeTo=function(e,t,n,r){new E(e,r,O.closeTo,!0).to.be.closeTo(t,n)},O.approximately=function(e,t,n,r){new E(e,r,O.approximately,!0).to.be.approximately(t,n)},O.sameMembers=function(e,t,n){new E(e,n,O.sameMembers,!0).to.have.same.members(t)},O.notSameMembers=function(e,t,n){new E(e,n,O.notSameMembers,!0).to.not.have.same.members(t)},O.sameDeepMembers=function(e,t,n){new E(e,n,O.sameDeepMembers,!0).to.have.same.deep.members(t)},O.notSameDeepMembers=function(e,t,n){new E(e,n,O.notSameDeepMembers,!0).to.not.have.same.deep.members(t)},O.sameOrderedMembers=function(e,t,n){new E(e,n,O.sameOrderedMembers,!0).to.have.same.ordered.members(t)},O.notSameOrderedMembers=function(e,t,n){new E(e,n,O.notSameOrderedMembers,!0).to.not.have.same.ordered.members(t)},O.sameDeepOrderedMembers=function(e,t,n){new E(e,n,O.sameDeepOrderedMembers,!0).to.have.same.deep.ordered.members(t)},O.notSameDeepOrderedMembers=function(e,t,n){new E(e,n,O.notSameDeepOrderedMembers,!0).to.not.have.same.deep.ordered.members(t)},O.includeMembers=function(e,t,n){new E(e,n,O.includeMembers,!0).to.include.members(t)},O.notIncludeMembers=function(e,t,n){new E(e,n,O.notIncludeMembers,!0).to.not.include.members(t)},O.includeDeepMembers=function(e,t,n){new E(e,n,O.includeDeepMembers,!0).to.include.deep.members(t)},O.notIncludeDeepMembers=function(e,t,n){new E(e,n,O.notIncludeDeepMembers,!0).to.not.include.deep.members(t)},O.includeOrderedMembers=function(e,t,n){new E(e,n,O.includeOrderedMembers,!0).to.include.ordered.members(t)},O.notIncludeOrderedMembers=function(e,t,n){new E(e,n,O.notIncludeOrderedMembers,!0).to.not.include.ordered.members(t)},O.includeDeepOrderedMembers=function(e,t,n){new E(e,n,O.includeDeepOrderedMembers,!0).to.include.deep.ordered.members(t)},O.notIncludeDeepOrderedMembers=function(e,t,n){new E(e,n,O.notIncludeDeepOrderedMembers,!0).to.not.include.deep.ordered.members(t)},O.oneOf=function(e,t,n){new E(e,n,O.oneOf,!0).to.be.oneOf(t)},O.isIterable=function(e,t){if(e==null||typeof e[Symbol.iterator]!=`function`)throw t=t?`${t} expected ${T(e)} to be an iterable`:`expected ${T(e)} to be an iterable`,new w(t,void 0,O.isIterable)},O.changes=function(e,t,n,r){arguments.length===3&&typeof t==`function`&&(r=n,n=null),new E(e,r,O.changes,!0).to.change(t,n)},O.changesBy=function(e,t,n,r,i){if(arguments.length===4&&typeof t==`function`){let e=r;r=n,i=e}else arguments.length===3&&(r=n,n=null);new E(e,i,O.changesBy,!0).to.change(t,n).by(r)},O.doesNotChange=function(e,t,n,r){return arguments.length===3&&typeof t==`function`&&(r=n,n=null),new E(e,r,O.doesNotChange,!0).to.not.change(t,n)},O.changesButNotBy=function(e,t,n,r,i){if(arguments.length===4&&typeof t==`function`){let e=r;r=n,i=e}else arguments.length===3&&(r=n,n=null);new E(e,i,O.changesButNotBy,!0).to.change(t,n).but.not.by(r)},O.increases=function(e,t,n,r){return arguments.length===3&&typeof t==`function`&&(r=n,n=null),new E(e,r,O.increases,!0).to.increase(t,n)},O.increasesBy=function(e,t,n,r,i){if(arguments.length===4&&typeof t==`function`){let e=r;r=n,i=e}else arguments.length===3&&(r=n,n=null);new E(e,i,O.increasesBy,!0).to.increase(t,n).by(r)},O.doesNotIncrease=function(e,t,n,r){return arguments.length===3&&typeof t==`function`&&(r=n,n=null),new E(e,r,O.doesNotIncrease,!0).to.not.increase(t,n)},O.increasesButNotBy=function(e,t,n,r,i){if(arguments.length===4&&typeof t==`function`){let e=r;r=n,i=e}else arguments.length===3&&(r=n,n=null);new E(e,i,O.increasesButNotBy,!0).to.increase(t,n).but.not.by(r)},O.decreases=function(e,t,n,r){return arguments.length===3&&typeof t==`function`&&(r=n,n=null),new E(e,r,O.decreases,!0).to.decrease(t,n)},O.decreasesBy=function(e,t,n,r,i){if(arguments.length===4&&typeof t==`function`){let e=r;r=n,i=e}else arguments.length===3&&(r=n,n=null);new E(e,i,O.decreasesBy,!0).to.decrease(t,n).by(r)},O.doesNotDecrease=function(e,t,n,r){return arguments.length===3&&typeof t==`function`&&(r=n,n=null),new E(e,r,O.doesNotDecrease,!0).to.not.decrease(t,n)},O.doesNotDecreaseBy=function(e,t,n,r,i){if(arguments.length===4&&typeof t==`function`){let e=r;r=n,i=e}else arguments.length===3&&(r=n,n=null);return new E(e,i,O.doesNotDecreaseBy,!0).to.not.decrease(t,n).by(r)},O.decreasesButNotBy=function(e,t,n,r,i){if(arguments.length===4&&typeof t==`function`){let e=r;r=n,i=e}else arguments.length===3&&(r=n,n=null);new E(e,i,O.decreasesButNotBy,!0).to.decrease(t,n).but.not.by(r)},O.ifError=function(e){if(e)throw e},O.isExtensible=function(e,t){new E(e,t,O.isExtensible,!0).to.be.extensible},O.isNotExtensible=function(e,t){new E(e,t,O.isNotExtensible,!0).to.not.be.extensible},O.isSealed=function(e,t){new E(e,t,O.isSealed,!0).to.be.sealed},O.isNotSealed=function(e,t){new E(e,t,O.isNotSealed,!0).to.not.be.sealed},O.isFrozen=function(e,t){new E(e,t,O.isFrozen,!0).to.be.frozen},O.isNotFrozen=function(e,t){new E(e,t,O.isNotFrozen,!0).to.not.be.frozen},O.isEmpty=function(e,t){new E(e,t,O.isEmpty,!0).to.be.empty},O.isNotEmpty=function(e,t){new E(e,t,O.isNotEmpty,!0).to.not.be.empty},O.containsSubset=function(e,t,n){new E(e,n).to.containSubset(t)},O.doesNotContainSubset=function(e,t,n){new E(e,n).to.not.containSubset(t)};for(let[e,t]of[[`isOk`,`ok`],[`isNotOk`,`notOk`],[`throws`,`throw`],[`throws`,`Throw`],[`isExtensible`,`extensible`],[`isNotExtensible`,`notExtensible`],[`isSealed`,`sealed`],[`isNotSealed`,`notSealed`],[`isFrozen`,`frozen`],[`isNotFrozen`,`notFrozen`],[`isEmpty`,`empty`],[`isNotEmpty`,`notEmpty`],[`isCallable`,`isFunction`],[`isNotCallable`,`isNotFunction`],[`containsSubset`,`containSubset`]])O[t]=O[e];var am=[];function om(e){let t={use:om,AssertionError:w,util:tc,config:du,expect:em,assert:O,Assertion:E,...tm};return~am.indexOf(e)||(e(t,tc),am.push(e)),t}x(om,`use`);var sm=Symbol.for(`matchers-object`),cm=Symbol.for(`$$jest-matchers-object`),lm=Symbol.for(`expect-global`),um=Symbol.for(`asymmetric-matchers-object`),dm=_.green,fm=_.red,pm=_.inverse,mm=_.bold,hm=_.dim;function gm(e,t=`received`,n=`expected`,r={}){let{comment:i=``,isDirectExpectCall:a=!1,isNot:o=!1,promise:s=``,secondArgument:c=``,expectedColor:l=dm,receivedColor:u=fm,secondArgumentColor:d=dm}=r,f=``,p=`expect`;return!a&&t!==``&&(f+=hm(`${p}(`)+u(t),p=`)`),s!==``&&(f+=hm(`${p}.`)+s,p=``),o&&(f+=`${hm(`${p}.`)}not`,p=``),e.includes(`.`)?p+=e:(f+=hm(`${p}.`)+e,p=``),n===``?p+=`()`:(f+=hm(`${p}(`)+l(n),c&&(f+=hm(`, `)+d(c)),p=`)`),i!==``&&(p+=` // ${i}`),p!==``&&(f+=hm(p)),f}var _m=`·`;function vm(e){return e.replace(/\s+$/gm,e=>_m.repeat(e.length))}function ym(e){return fm(vm(Cr(e)))}function bm(e){return dm(vm(Cr(e)))}function xm(){return{EXPECTED_COLOR:dm,RECEIVED_COLOR:fm,INVERTED_COLOR:pm,BOLD_WEIGHT:mm,DIM_COLOR:hm,diff:mo,matcherHint:gm,printReceived:ym,printExpected:bm,printDiffOrStringify:wo,printWithType:Sm}}function Sm(e,t,n){let r=ni(t);return(r!==`null`&&r!==`undefined`?`${e} has type:  ${r}
`:``)+`${e} has value: ${n(t)}`}function Cm(){return globalThis[cm].customEqualityTesters}function k(e,t,n,r){return n||=[],eh(e,t,[],[],n,r?ih:rh)}function wm(e){return!!e&&typeof e==`object`&&`asymmetricMatch`in e&&ah(`Function`,e.asymmetricMatch)}function Tm(e,t,n){let r=wm(e),i=wm(t);if(r&&i)return;let a=n.filter(e=>!(e===bh||yh.has(e)));if(r)return e.asymmetricMatch(t,a);if(i)return t.asymmetricMatch(e,a)}function Em(e){if(typeof Error.isError==`function`)return Error.isError(e);switch(Object.prototype.toString.call(e)){case`[object Error]`:case`[object Exception]`:case`[object DOMException]`:return!0;default:return e instanceof Error}}function eh(e,t,n,r,i,a){let o=!0,s=Tm(e,t,i);if(s!==void 0)return s;let c={equals:k};for(let n=0;n<i.length;n++){let r=i[n].call(c,e,t,i);if(r!==void 0)return r}if(typeof URL==`function`&&e instanceof URL&&t instanceof URL)return e.href===t.href;if(Object.is(e,t))return!0;if(e===null||t===null)return e===t;let l=Object.prototype.toString.call(e);if(l!==Object.prototype.toString.call(t))return!1;switch(l){case`[object Boolean]`:case`[object String]`:case`[object Number]`:return typeof e==typeof t?typeof e!=`object`&&typeof t!=`object`?Object.is(e,t):Object.is(e.valueOf(),t.valueOf()):!1;case`[object Date]`:{let n=+e,r=+t;return n===r||Number.isNaN(n)&&Number.isNaN(r)}case`[object RegExp]`:return e.source===t.source&&e.flags===t.flags;case`[object Temporal.Instant]`:case`[object Temporal.ZonedDateTime]`:case`[object Temporal.PlainDateTime]`:case`[object Temporal.PlainDate]`:case`[object Temporal.PlainTime]`:case`[object Temporal.PlainYearMonth]`:case`[object Temporal.PlainMonthDay]`:return e.equals(t);case`[object Temporal.Duration]`:return e.toString()===t.toString()}if(typeof e!=`object`||typeof t!=`object`)return!1;if(oh(e)&&oh(t))return e.isEqualNode(t);let u=n.length;for(;u--;)if(n[u]===e)return r[u]===t;else if(r[u]===t)return!1;if(n.push(e),r.push(t),l===`[object Array]`&&e.length!==t.length)return!1;if(Em(e)&&Em(t))try{return th(e,t,n,r,i,a)}finally{n.pop(),r.pop()}let d=nh(e,a),f,p=d.length;if(nh(t,a).length!==p)return!1;for(;p--;)if(f=d[p],!(o=a(t,f)&&eh(e[f],t[f],n,r,i,a)))return!1;return n.pop(),r.pop(),o}function th(e,t,n,r,i,a){let o=Object.prototype.toString.call(e)===Object.prototype.toString.call(t)&&e.name===t.name&&e.message===t.message;return t.cause!==void 0&&(o&&=eh(e.cause,t.cause,n,r,i,a)),e instanceof AggregateError&&t instanceof AggregateError&&(o&&=eh(e.errors,t.errors,n,r,i,a)),o&&=eh({...e},{...t},n,r,i,a)}function nh(e,t){let n=[];for(let r in e)t(e,r)&&n.push(r);for(let t of Object.getOwnPropertySymbols(e))Object.getOwnPropertyDescriptor(e,t).enumerable&&n.push(t);return n}function rh(e,t){return ih(e,t)&&e[t]!==void 0}function ih(e,t){return Object.hasOwn(e,t)}function ah(e,t){return Object.prototype.toString.apply(t)===`[object ${e}]`}function oh(e){return typeof e==`object`&&!!e&&`nodeType`in e&&typeof e.nodeType==`number`&&`nodeName`in e&&typeof e.nodeName==`string`&&`isEqualNode`in e&&typeof e.isEqualNode==`function`}var sh=`@@__IMMUTABLE_KEYED__@@`,ch=`@@__IMMUTABLE_SET__@@`,lh=`@@__IMMUTABLE_LIST__@@`,uh=`@@__IMMUTABLE_ORDERED__@@`,dh=`@@__IMMUTABLE_RECORD__@@`;function fh(e){return typeof e==`object`&&!!e&&!Array.isArray(e)}var ph=Symbol.iterator;function mh(e){return!!(e!=null&&e[ph])}function hh(e){return ArrayBuffer.isView(e)}function gh(e){return Object.keys(e).slice(e.length).map(t=>[t,Reflect.get(e,t)])}function _h(e,t,n=[],r=[],i=[]){if(typeof e!=`object`||typeof t!=`object`||Array.isArray(e)||Array.isArray(t)||!mh(e)||!mh(t))return;if(e.constructor!==t.constructor)return!1;let a=r.length;for(;a--;)if(r[a]===e)return i[a]===t;r.push(e),i.push(t);let o=[...n.filter(e=>e!==_h),function(e,t){return _h(e,t,[...n],[...r],[...i])}];if(e.size!==void 0){if(e.size!==t.size)return!1;if(ah(`Set`,e)||function(e){return!!(e&&e[ch]&&!e[uh])}(e)){let n=!0;for(let r of e)if(!t.has(r)){let e=!1;for(let n of t)k(r,n,o)===!0&&(e=!0);if(e===!1){n=!1;break}}return r.pop(),i.pop(),n}if(ah(`Map`,e)||function(e){return!!(e&&e[sh]&&!e[uh])}(e)){let n=!0;for(let r of e)if(!t.has(r[0])||!k(r[1],t.get(r[0]),o)){let e=!1;for(let n of t){let t=k(r[0],n[0],o),i=!1;t===!0&&(i=k(r[1],n[1],o)),i===!0&&(e=!0)}if(e===!1){n=!1;break}}return r.pop(),i.pop(),n}}if(hh(e)&&hh(t)){if(e.length!==t.length)return!1;for(let n=0;n<e.length;n++)if(!Object.is(e[n],t[n])&&!k(e[n],t[n],o))return!1;return k(gh(e),gh(t),o)?(r.pop(),i.pop(),!0):!1}let s=t[ph]();for(let t of e){let e=s.next();if(e.done||!k(t,e.value,o))return!1}return!s.next().done||!(e&&fh(e)&&e[lh])&&!(e&&fh(e)&&e[sh]&&e[uh])&&!(e&&fh(e)&&e[ch]&&e[uh])&&!(e&&fh(e)&&e[dh])&&!k(Object.entries(e),Object.entries(t),o)?!1:(r.pop(),i.pop(),!0)}function vh(e,t){return!e||typeof e!=`object`||e===Object.prototype?!1:Object.hasOwn(e,t)||vh(Object.getPrototypeOf(e),t)}var yh=new WeakSet;function bh(e,t,n=[]){let r=n.filter(e=>e!==bh),i=(e=new WeakMap)=>function(e){return yh.add(e),e}((t,n)=>{if(ti(n)&&!Em(n)&&!Array.isArray(n)&&!(n instanceof Date)&&!(n instanceof Set)&&!(n instanceof Map))return Object.keys(n).every(a=>{if(n[a]!=null&&typeof n[a]==`object`){if(e.has(n[a]))return k(t[a],n[a],r);e.set(n[a],!0)}let o=t!=null&&vh(t,a)&&k(t[a],n[a],[...r,i(e)]);return e.delete(n[a]),o})});return i()(e,t)}function xh(e,t){if(e!=null&&t!=null&&e.constructor!==t.constructor)return!1}function Sh(e,t){let n=e,r=t;if(!(e instanceof DataView&&t instanceof DataView)){if(!(e instanceof ArrayBuffer)||!(t instanceof ArrayBuffer))return;try{n=new DataView(e),r=new DataView(t)}catch{return}}if(n.byteLength!==r.byteLength)return!1;for(let e=0;e<n.byteLength;e++)if(n.getUint8(e)!==r.getUint8(e))return!1;return!0}function Ch(e,t,n=[]){if(!Array.isArray(e)||!Array.isArray(t))return;let r=Object.keys(e),i=Object.keys(t);return k(e,t,n.filter(e=>e!==Ch),!0)&&k(r,i)}function wh(e,t=`#{this}`,n=`#{exp}`){let r=`expected ${t} to be ${n} // Object.is equality`;return[`toStrictEqual`,`toEqual`].includes(e)?`${r}

If it should pass with deep equality, replace "toBe" with "${e}"

Expected: ${t}
Received: serializes to the same string
`:r}function Th(e,t){return`${t} ${e}${t===1?``:`s`}`}function Eh(e){return[...Object.keys(e),...Object.getOwnPropertySymbols(e).filter(t=>Object.getOwnPropertyDescriptor(e,t)?.enumerable)]}function eg(e,t,n){let r=0,i=(e=new WeakMap)=>(t,a)=>{if(Array.isArray(t)){if(Array.isArray(a)&&a.length===t.length)return a.map((n,r)=>i(e)(t[r],n))}else if(t instanceof Date)return t;else if(ti(t)&&ti(a)){if(k(t,a,[...n,_h,bh]))return a;let o={};e.set(t,o),typeof t.constructor==`function`&&typeof t.constructor.name==`string`&&Object.defineProperty(o,"constructor",{enumerable:!1,value:t.constructor});for(let n of Eh(t))vh(a,n)?o[n]=e.has(t[n])?e.get(t[n]):i(e)(t[n],a[n]):e.has(t[n])||(r+=1,ti(t[n])&&(r+=Eh(t[n]).length),i(e)(t[n],a[n]));if(Eh(o).length>0)return o}return t};return{subset:i()(e,t),stripped:r}}function tg(e){return!!e&&(typeof e==`object`||typeof e==`function`)&&e[`~standard`]&&typeof e[`~standard`].validate==`function`}if(!Object.hasOwn(globalThis,sm)){let e=new WeakMap,t=Object.create(null),n=[],r=Object.create(null);Object.defineProperty(globalThis,sm,{configurable:!0,get:()=>e}),Object.defineProperty(globalThis,cm,{configurable:!0,get:()=>({state:e.get(globalThis[lm]),matchers:t,customEqualityTesters:n})}),Object.defineProperty(globalThis,um,{configurable:!0,get:()=>r})}function ng(e){return globalThis[sm].get(e)}var rg=class{sample;inverse;$$typeof=Symbol.for(`jest.asymmetricMatcher`);constructor(e,t=!1){this.sample=e,this.inverse=t}getMatcherContext(e){return{...ng(e||globalThis[lm]),equals:k,isNot:this.inverse,customTesters:Cm(),utils:{...xm(),diff:mo,stringify:Cr,iterableEquality:_h,subsetEquality:bh}}}};rg.prototype[Symbol.for(`chai/inspect`)]=function(e){let t=Cr(this,e.depth,{min:!0});return t.length<=e.truncate?t:`${this.toString()}{…}`};var ig=class extends rg{constructor(e,t=!1){if(!ah(`String`,e))throw Error(`Expected is not a string`);super(e,t)}asymmetricMatch(e){let t=ah(`String`,e)&&e.includes(this.sample);return this.inverse?!t:t}toString(){return`String${this.inverse?`Not`:``}Containing`}getExpectedType(){return`string`}},ag=class extends rg{asymmetricMatch(e){return e!=null}toString(){return`Anything`}toAsymmetricMatcher(){return`Anything`}},og=class extends rg{constructor(e,t=!1){super(e,t)}getPrototype(e){return Object.getPrototypeOf?Object.getPrototypeOf(e):e.constructor.prototype===e?null:e.constructor.prototype}hasProperty(e,t){return e?Object.hasOwn(e,t)?!0:this.hasProperty(this.getPrototype(e),t):!1}getProperties(e){return[...Object.keys(e),...Object.getOwnPropertySymbols(e).filter(t=>Object.getOwnPropertyDescriptor(e,t)?.enumerable)]}asymmetricMatch(e,t){if(typeof this.sample!=`object`)throw TypeError(`You must provide an object to ${this.toString()}, not '${typeof this.sample}'.`);let n=!0,r=this.getProperties(this.sample);for(let i of r)if(!this.hasProperty(e,i)||!k(this.sample[i],e[i],t)){n=!1;break}return this.inverse?!n:n}toString(){return`Object${this.inverse?`Not`:``}Containing`}getExpectedType(){return`object`}},sg=class extends rg{constructor(e,t=!1){super(e,t)}asymmetricMatch(e,t){if(!Array.isArray(this.sample))throw TypeError(`You must provide an array to ${this.toString()}, not '${typeof this.sample}'.`);let n=this.sample.length===0||Array.isArray(e)&&this.sample.every(n=>e.some(e=>k(n,e,t)));return this.inverse?!n:n}toString(){return`Array${this.inverse?`Not`:``}Containing`}getExpectedType(){return`array`}},cg=class extends rg{constructor(e){if(e===void 0)throw TypeError(`any() expects to be passed a constructor function. Please pass one or use anything() to match any object.`);super(e)}fnNameFor(e){if(e.name)return e.name;let t=Function.prototype.toString.call(e).match(/^(?:async)?\s*function\s*(?:\*\s*)?([\w$]+)\s*\(/);return t?t[1]:`<anonymous>`}asymmetricMatch(e){return this.sample===String?typeof e==`string`||e instanceof String:this.sample===Number?typeof e==`number`||e instanceof Number:this.sample===Function?typeof e==`function`||typeof e==`function`:this.sample===Boolean?typeof e==`boolean`||e instanceof Boolean:this.sample===BigInt?typeof e==`bigint`||e instanceof BigInt:this.sample===Symbol?typeof e==`symbol`||e instanceof Symbol:this.sample===Object?typeof e==`object`:e instanceof this.sample}toString(){return`Any`}getExpectedType(){return this.sample===String?`string`:this.sample===Number?`number`:this.sample===Function?`function`:this.sample===Object?`object`:this.sample===Boolean?`boolean`:this.fnNameFor(this.sample)}toAsymmetricMatcher(){return`Any<${this.fnNameFor(this.sample)}>`}},lg=class extends rg{constructor(e,t=!1){if(!ah(`String`,e)&&!ah(`RegExp`,e))throw Error(`Expected is not a String or a RegExp`);super(new RegExp(e),t)}asymmetricMatch(e){let t=ah(`String`,e)&&this.sample.test(e);return this.inverse?!t:t}toString(){return`String${this.inverse?`Not`:``}Matching`}getExpectedType(){return`string`}},ug=class extends rg{precision;constructor(e,t=2,n=!1){if(!ah(`Number`,e))throw Error(`Expected is not a Number`);if(!ah(`Number`,t))throw Error(`Precision is not a Number`);super(e),this.inverse=n,this.precision=t}asymmetricMatch(e){if(!ah(`Number`,e))return!1;let t=!1;return t=e===1/0&&this.sample===1/0||e===-1/0&&this.sample===-1/0||Math.abs(this.sample-e)<10**-this.precision/2,this.inverse?!t:t}toString(){return`Number${this.inverse?`Not`:``}CloseTo`}getExpectedType(){return`number`}toAsymmetricMatcher(){return[this.toString(),this.sample,`(${Th(`digit`,this.precision)})`].join(` `)}},dg=class extends rg{result;constructor(e,t=!1){if(!tg(e))throw TypeError(`SchemaMatching expected to receive a Standard Schema.`);super(e,t)}asymmetricMatch(e){let t=this.sample[`~standard`].validate(e);if(t instanceof Promise)throw TypeError(`Async schema validation is not supported in asymmetric matchers.`);this.result=t;let n=!this.result.issues||this.result.issues.length===0;return this.inverse?!n:n}toString(){return`Schema${this.inverse?`Not`:``}Matching`}getExpectedType(){return`object`}toAsymmetricMatcher(){let{utils:e}=this.getMatcherContext();return(this.result?.issues||[]).length>0?`${this.toString()} ${e.stringify(this.result,void 0,{printBasicPrototype:!1})}`:this.toString()}},fg=(e,t)=>{t.addMethod(e.expect,`anything`,()=>new ag),t.addMethod(e.expect,`any`,e=>new cg(e)),t.addMethod(e.expect,`stringContaining`,e=>new ig(e)),t.addMethod(e.expect,`objectContaining`,e=>new og(e)),t.addMethod(e.expect,`arrayContaining`,e=>new sg(e)),t.addMethod(e.expect,`stringMatching`,e=>new lg(e)),t.addMethod(e.expect,`closeTo`,(e,t)=>new ug(e,t)),t.addMethod(e.expect,`schemaMatching`,e=>new dg(e)),e.expect.not={stringContaining:e=>new ig(e,!0),objectContaining:e=>new og(e,!0),arrayContaining:e=>new sg(e,!0),stringMatching:e=>new lg(e,!0),closeTo:(e,t)=>new ug(e,t,!0),schemaMatching:e=>new dg(e,!0)}};function pg(e,t,n){let r=e.flag(t,`soft`)?`.soft`:``,i=e.flag(t,`negate`)?`not.`:``,a=`${e.flag(t,`_name`)}(${n?`expected`:``})`,o=e.flag(t,`promise`);return`expect${r}(actual)${o?`.${o}`:``}.${i}${a}`}function mg(e,t,n,r,i){let a=e;if(a&&t instanceof Promise){t=t.finally(()=>{if(!a.promises)return;let e=a.promises.indexOf(t);e!==-1&&a.promises.splice(e,1)}),a.promises||=[],i&&(t=t.then(si,e=>{hg(a,e)})),a.promises.push(t);let e=!1;return a.onFinished??=[],a.onFinished.push(()=>{if(!e){let e=Error(`Promise returned by \`${n}\` was not awaited. This assertion is asynchronous and must be awaited; otherwise, it is not guaranteed to complete before the test finishes:

await ${n}
`);throw r.stack&&(e.stack=r.stack.replace(r.message,e.message)),e}}),{then(n,r){return e=!0,t.then(n,r)},catch(n){return e=!0,t.catch(n)},finally(n){return e=!0,t.finally(n)},[Symbol.toStringTag]:`Promise`}}return t}function hg(e,t){e.result||={state:`fail`},e.result.state=`fail`,e.result.errors||=[],e.result.errors.push(Ss(t))}function gg(e,t,n){return function(...r){if(t!==`withTest`&&e.flag(this,`_name`,t),!e.flag(this,`soft`)||e.flag(this,`promise`))try{return n.apply(this,r)}finally{}let i=e.flag(this,`vitest-test`);if(!i)throw Error(`expect.soft() can only be used inside a test`);try{let e=n.apply(this,r);return e&&typeof e==`object`&&typeof e.then==`function`?e.then(si,e=>{hg(i,e)}):e}catch(e){hg(i,e)}}}var _g=(e,t)=>{let{AssertionError:n}=e,r=Cm();function i(n,r){let i=n=>{let i=gg(t,n,r);t.addMethod(e.Assertion.prototype,n,i),t.addMethod(globalThis[cm].matchers,n,i)};Array.isArray(n)?n.forEach(e=>i(e)):i(n)}[`throw`,`throws`,`Throw`].forEach(r=>{t.overwriteMethod(e.Assertion.prototype,r,e=>function(...r){let i=t.flag(this,`promise`),a=t.flag(this,`object`),o=t.flag(this,`negate`);if(i===`rejects`)t.flag(this,`object`,()=>{throw a});else if(i===`resolves`&&typeof a!=`function`){if(o)return;{let e=t.flag(this,`message`)||`expected promise to throw an error, but it didn't`;throw new n(e,{showDiff:!1},t.flag(this,`ssfi`))}}e.apply(this,r)})}),i(`withTest`,function(e){return t.flag(this,`vitest-test`,e),this}),i(`toEqual`,function(e){let n=t.flag(this,`object`),i=k(n,e,[...r,_h]);return this.assert(i,`expected #{this} to deeply equal #{exp}`,`expected #{this} to not deeply equal #{exp}`,e,n)}),i(`toStrictEqual`,function(e){let n=t.flag(this,`object`),i=k(n,e,[...r,_h,xh,Ch,Sh],!0);return this.assert(i,`expected #{this} to strictly equal #{exp}`,`expected #{this} to not strictly equal #{exp}`,e,n)}),i(`toBe`,function(e){let t=this._obj,n=Object.is(t,e),i=``;return n||(k(t,e,[...r,_h,xh,Ch,Sh],!0)?i=`toStrictEqual`:k(t,e,[...r,_h])&&(i=`toEqual`)),this.assert(n,wh(i),`expected #{this} not to be #{exp} // Object.is equality`,e,t)}),i(`toMatchObject`,function(e){let i=this._obj,a=k(i,e,[...r,_h,bh]),o=t.flag(this,`negate`),{subset:s,stripped:c}=eg(i,e,r);if(a&&o||!a&&!o){let r=t.getMessage(this,[a,`expected #{this} to match object #{exp}`,`expected #{this} to not match object #{exp}`,e,s,!1]),i=c===0?r:`${r}
(${c} matching ${c===1?`property`:`properties`} omitted from actual)`;throw new n(i,{showDiff:!0,expected:e,actual:s})}}),i(`toMatch`,function(e){let t=this._obj;if(typeof t!=`string`)throw TypeError(`.toMatch() expects to receive a string, but got ${typeof t}`);return this.assert(typeof e==`string`?t.includes(e):t.match(e),`expected #{this} to match #{exp}`,`expected #{this} not to match #{exp}`,e,t)}),i(`toContain`,function(e){let n=this._obj;if(typeof Node<`u`&&n instanceof Node){if(!(e instanceof Node))throw TypeError(`toContain() expected a DOM node as the argument, but got ${typeof e}`);return this.assert(n.contains(e),`expected #{this} to contain element #{exp}`,`expected #{this} not to contain element #{exp}`,e,n)}if(typeof DOMTokenList<`u`&&n instanceof DOMTokenList){ei(e,`class name`,[`string`]);let r=t.flag(this,`negate`)?n.value.replace(e,``).trim():`${n.value} ${e}`;return this.assert(n.contains(e),`expected "${n.value}" to contain "${e}"`,`expected "${n.value}" not to contain "${e}"`,r,n.value)}return typeof n==`string`&&typeof e==`string`?this.assert(n.includes(e),`expected #{this} to contain #{exp}`,`expected #{this} not to contain #{exp}`,e,n):(n!=null&&typeof n!=`string`&&t.flag(this,`object`,Array.from(n)),this.contain(e))}),i(`toContainEqual`,function(e){let n=t.flag(this,`object`),i=Array.from(n).findIndex(t=>k(t,e,[...r,_h]));this.assert(i!==-1,`expected #{this} to deep equally contain #{exp}`,`expected #{this} to not deep equally contain #{exp}`,e)}),i(`toBeTruthy`,function(){let e=t.flag(this,`object`);this.assert(!!e,`expected #{this} to be truthy`,`expected #{this} to not be truthy`,!0,e)}),i(`toBeFalsy`,function(){let e=t.flag(this,`object`);this.assert(!e,`expected #{this} to be falsy`,`expected #{this} to not be falsy`,!1,e)}),i(`toBeGreaterThan`,function(e){let t=this._obj;return ei(t,`actual`,[`number`,`bigint`]),ei(e,`expected`,[`number`,`bigint`]),this.assert(t>e,`expected ${t} to be greater than ${e}`,`expected ${t} to be not greater than ${e}`,e,t,!1)}),i(`toBeGreaterThanOrEqual`,function(e){let t=this._obj;return ei(t,`actual`,[`number`,`bigint`]),ei(e,`expected`,[`number`,`bigint`]),this.assert(t>=e,`expected ${t} to be greater than or equal to ${e}`,`expected ${t} to be not greater than or equal to ${e}`,e,t,!1)}),i(`toBeLessThan`,function(e){let t=this._obj;return ei(t,`actual`,[`number`,`bigint`]),ei(e,`expected`,[`number`,`bigint`]),this.assert(t<e,`expected ${t} to be less than ${e}`,`expected ${t} to be not less than ${e}`,e,t,!1)}),i(`toBeLessThanOrEqual`,function(e){let t=this._obj;return ei(t,`actual`,[`number`,`bigint`]),ei(e,`expected`,[`number`,`bigint`]),this.assert(t<=e,`expected ${t} to be less than or equal to ${e}`,`expected ${t} to be not less than or equal to ${e}`,e,t,!1)}),i(`toBeNaN`,function(){let e=t.flag(this,`object`);this.assert(Number.isNaN(e),`expected #{this} to be NaN`,`expected #{this} not to be NaN`,NaN,e)}),i(`toBeUndefined`,function(){let e=t.flag(this,`object`);this.assert(e===void 0,`expected #{this} to be undefined`,`expected #{this} not to be undefined`,void 0,e)}),i(`toBeNull`,function(){let e=t.flag(this,`object`);this.assert(e===null,`expected #{this} to be null`,`expected #{this} not to be null`,null,e)}),i(`toBeNullable`,function(){let e=t.flag(this,`object`);this.assert(e==null,`expected #{this} to be nullish`,`expected #{this} not to be nullish`,null,e)}),i(`toBeDefined`,function(){let e=t.flag(this,`object`);this.assert(e!==void 0,`expected #{this} to be defined`,`expected #{this} to be undefined`,e)}),i(`toBeTypeOf`,function(e){let t=typeof this._obj,n=e===t;return this.assert(n,`expected #{this} to be type of #{exp}`,`expected #{this} not to be type of #{exp}`,e,t)}),i(`toBeInstanceOf`,function(e){return this.instanceOf(e)}),i(`toHaveLength`,function(e){return this.have.length(e)}),i(`toHaveProperty`,function(...e){Array.isArray(e[0])&&(e[0]=e[0].map(e=>String(e).replace(/([.[\]])/g,`\\$1`)).join(`.`));let n=this._obj;if(n==null)throw TypeError(`.toHaveProperty() expects to receive a valid object, but got ${n}`);let[i,a]=e,{value:o,exists:s}=Object.hasOwn(n,i)?{value:n[i],exists:!0}:t.getPathInfo(n,i),c=s&&(e.length===1||k(a,o,[...r,_h])),l=e.length===1?``:` with value ${Tr(a,{truncate:40})}`;return this.assert(c,`expected #{this} to have property "${i}"${l}`,`expected #{this} to not have property "${i}"${l}`,a,s?o:void 0)}),i(`toBeCloseTo`,function(e,t=2){let n=this._obj,r=!1,i=0,a=0;return e===1/0&&n===1/0||e===-1/0&&n===-1/0?r=!0:(i=10**-t/2,a=Math.abs(n-e),r=a<i),this.assert(r,`expected #{this} to be close to #{exp}, received difference is ${a}, but expected ${i}`,`expected #{this} to not be close to #{exp}, received difference is ${a}, but expected ${i}`,e,n,!1)});function a(e){return function(e){if(!fs(e._obj))throw TypeError(`${t.inspect(e._obj)} is not a spy or a call to a spy!`)}(e),e._obj}i([`toHaveBeenCalledTimes`,`toBeCalledTimes`],function(e){let t=a(this),n=t.getMockName(),r=t.mock.calls.length;return this.assert(r===e,`expected "${n}" to be called #{exp} times, but got ${r} times`,`expected "${n}" to not be called #{exp} times`,e,r,!1)}),i(`toHaveBeenCalledOnce`,function(){let e=a(this),t=e.getMockName(),n=e.mock.calls.length;return this.assert(n===1,`expected "${t}" to be called once, but got ${n} times`,`expected "${t}" to not be called once`,1,n,!1)}),i([`toHaveBeenCalled`,`toBeCalled`],function(){let e=a(this),r=e.getMockName(),i=e.mock.calls.length,o=i>0,s=t.flag(this,`negate`),c=t.getMessage(this,[o,`expected "${r}" to be called at least once`,`expected "${r}" to not be called at all, but actually been called ${i} times`,!0,o]);if(o&&s&&(c=yg(e,c)),o&&s||!o&&!s)throw new n(c)});function o(e,t){return e.length===t.length&&e.every((e,n)=>k(e,t[n],[...r,_h]))}i([`toHaveBeenCalledWith`,`toBeCalledWith`],function(...e){let r=a(this),i=r.getMockName(),s=r.mock.calls.some(t=>o(t,e)),c=t.flag(this,`negate`);if(s&&c||!s&&!c){let a=t.getMessage(this,[s,`expected "${i}" to be called with arguments: #{exp}`,`expected "${i}" to not be called with arguments: #{exp}`,e]);throw new n(yg(r,a,e))}}),i(`toHaveBeenCalledExactlyOnceWith`,function(...e){let r=a(this),i=r.getMockName(),s=r.mock.calls.length,c=r.mock.calls.some(t=>o(t,e))&&s===1,l=t.flag(this,`negate`);if(c&&l||!c&&!l){let a=t.getMessage(this,[c,`expected "${i}" to be called once with arguments: #{exp}`,`expected "${i}" to not be called once with arguments: #{exp}`,e]);throw new n(yg(r,a,e))}}),i(`toHaveBeenNthCalledWith`,function(e,...t){let n=a(this),r=n.getMockName(),i=n.mock.calls[e-1],s=n.mock.calls.length,c=e<=s;this.assert(i&&o(i,t),`expected ${ci(e)} "${r}" call to have been called with #{exp}${c?``:`, but called only ${s} times`}`,`expected ${ci(e)} "${r}" call to not have been called with #{exp}`,t,i,c)}),i(`toHaveBeenLastCalledWith`,function(...e){let t=a(this),n=t.getMockName(),r=t.mock.calls.at(-1);this.assert(r&&o(r,e),`expected last "${n}" call to have been called with #{exp}`,`expected last "${n}" call to not have been called with #{exp}`,e,r)});function s(e,t,n){let r=e.mock.invocationCallOrder,i=t.mock.invocationCallOrder;return r.length===0?!n:i.length!==0&&r[0]<i[0]}i([`toHaveBeenCalledBefore`],function(e,n=!0){let r=a(this);if(!fs(e))throw TypeError(`${t.inspect(e)} is not a spy or a call to a spy`);this.assert(s(r,e,n),`expected "${r.getMockName()}" to have been called before "${e.getMockName()}"`,`expected "${r.getMockName()}" to not have been called before "${e.getMockName()}"`,e,r)}),i([`toHaveBeenCalledAfter`],function(e,n=!0){let r=a(this);if(!fs(e))throw TypeError(`${t.inspect(e)} is not a spy or a call to a spy`);this.assert(s(e,r,n),`expected "${r.getMockName()}" to have been called after "${e.getMockName()}"`,`expected "${r.getMockName()}" to not have been called after "${e.getMockName()}"`,e,r)}),i([`toThrow`,`toThrowError`],function(e){if(typeof e==`string`||e===void 0||e instanceof RegExp)return this.throws(e);let i=this._obj,a=t.flag(this,`promise`),o=t.flag(this,`negate`),s=null;if(a===`rejects`)s=i;else if(a===`resolves`&&typeof i!=`function`){if(o)return;{let e=t.flag(this,`message`)||`expected promise to throw an error, but it didn't`;throw new n(e,{showDiff:!1},t.flag(this,`ssfi`))}}else{let e=!1;try{i()}catch(t){e=!0,s=t}if(!e&&!o){let e=t.flag(this,`message`)||`expected function to throw an error, but it didn't`;throw new n(e,{showDiff:!1},t.flag(this,`ssfi`))}}if(typeof e==`function`){let t=e.name||e.prototype.constructor.name;return this.assert(s&&s instanceof e,`expected error to be instance of ${t}`,`expected error not to be instance of ${t}`,e,s)}if(Em(e)){let t=k(s,e,[...r,_h]);return this.assert(t,`expected a thrown error to be #{exp}`,`expected a thrown error not to be #{exp}`,e,s)}if(typeof e==`object`&&`asymmetricMatch`in e&&typeof e.asymmetricMatch==`function`){let t=e;return this.assert(s&&t.asymmetricMatch(s,[...r,_h]),`expected error to match asymmetric matcher`,`expected error not to match asymmetric matcher`,t,s)}let c=k(s,e,[...r,_h]);return this.assert(c,`expected a thrown value to equal #{exp}`,`expected a thrown value not to equal #{exp}`,e,s)}),[{name:`toHaveResolved`,condition:e=>e.mock.settledResults.length>0&&e.mock.settledResults.some(({type:e})=>e===`fulfilled`),action:`resolved`},{name:[`toHaveReturned`,`toReturn`],condition:e=>e.mock.calls.length>0&&e.mock.results.some(({type:e})=>e!==`throw`),action:`called`}].forEach(({name:e,condition:t,action:n})=>{i(e,function(){let e=a(this),r=e.getMockName(),i=t(e);this.assert(i,`expected "${r}" to be successfully ${n} at least once`,`expected "${r}" to not be successfully ${n}`,i,!i,!1)})}),[{name:`toHaveResolvedTimes`,condition:(e,t)=>e.mock.settledResults.reduce((e,{type:t})=>t===`fulfilled`?++e:e,0)===t,action:`resolved`},{name:[`toHaveReturnedTimes`,`toReturnTimes`],condition:(e,t)=>e.mock.results.reduce((e,{type:t})=>t===`throw`?e:++e,0)===t,action:`called`}].forEach(({name:e,condition:t,action:n})=>{i(e,function(e){let r=a(this),i=r.getMockName(),o=t(r,e);this.assert(o,`expected "${i}" to be successfully ${n} ${e} times`,`expected "${i}" to not be successfully ${n} ${e} times`,`expected resolved times: ${e}`,`received resolved times: ${o}`,!1)})}),[{name:`toHaveResolvedWith`,condition:(e,t)=>e.mock.settledResults.some(({type:e,value:n})=>e===`fulfilled`&&k(t,n,[...r,_h])),action:`resolve`},{name:[`toHaveReturnedWith`,`toReturnWith`],condition:(e,t)=>e.mock.results.some(({type:e,value:n})=>e===`return`&&k(t,n,[...r,_h])),action:`return`}].forEach(({name:e,condition:r,action:o})=>{i(e,function(e){let i=a(this),s=r(i,e),c=t.flag(this,`negate`);if(s&&c||!s&&!c){let r=i.getMockName(),a=t.getMessage(this,[s,`expected "${r}" to ${o} with: #{exp} at least once`,`expected "${r}" to not ${o} with: #{exp}`,e]),c=o===`return`?i.mock.results:i.mock.settledResults;throw new n(function(e,t,n,r){return t.length&&(n+=_.gray(`

Received:

${t.map((t,n)=>{let i=_.bold(`  ${ci(n+1)} ${e.getMockName()} call return:

`);return i+=r?vg(r,t.value):Cr(t).split(`
`).map(e=>`    ${e}`).join(`
`),i+=`
`}).join(`
`)}`)),n+=_.gray(`

Number of calls: ${_.bold(e.mock.calls.length)}
`)}(i,c,a,e))}})}),[{name:`toHaveLastResolvedWith`,condition:(e,t)=>{let n=e.mock.settledResults.at(-1);return!!(n&&n.type===`fulfilled`&&k(n.value,t,[...r,_h]))},action:`resolve`},{name:`toHaveLastReturnedWith`,condition:(e,t)=>{let n=e.mock.results.at(-1);return!!(n&&n.type===`return`&&k(n.value,t,[...r,_h]))},action:`return`}].forEach(({name:e,condition:t,action:n})=>{i(e,function(e){let r=a(this),i=(n===`return`?r.mock.results:r.mock.settledResults).at(-1),o=r.getMockName();this.assert(t(r,e),`expected last "${o}" call to ${n} #{exp}`,`expected last "${o}" call to not ${n} #{exp}`,e,i?.value)})}),[{name:`toHaveNthResolvedWith`,condition:(e,t,n)=>{let i=e.mock.settledResults[t-1];return i&&i.type===`fulfilled`&&k(i.value,n,[...r,_h])},action:`resolve`},{name:`toHaveNthReturnedWith`,condition:(e,t,n)=>{let i=e.mock.results[t-1];return i&&i.type===`return`&&k(i.value,n,[...r,_h])},action:`return`}].forEach(({name:e,condition:t,action:n})=>{i(e,function(e,r){let i=a(this),o=i.getMockName(),s=(n===`return`?i.mock.results:i.mock.settledResults)[e-1],c=`${ci(e)} call`;this.assert(t(i,e,r),`expected ${c} "${o}" call to ${n} #{exp}`,`expected ${c} "${o}" call to not ${n} #{exp}`,r,s?.value)})}),i(`withContext`,function(e){for(let n in e)t.flag(this,n,e[n]);return this}),t.addProperty(e.Assertion.prototype,`resolves`,function(){let r=Error(`resolves`);t.flag(this,`promise`,`resolves`),t.flag(this,`error`,r);let i=t.flag(this,`vitest-test`),a=t.flag(this,`object`);if(t.flag(this,`poll`))throw SyntaxError(`expect.poll() is not supported in combination with .resolves`);if(typeof a?.then!=`function`)throw TypeError(`You must provide a Promise to expect() when using .resolves, not '${typeof a}'.`);let o=new Proxy(this,{get:(s,c,l)=>{let u=Reflect.get(s,c,l);return typeof u==`function`?(...e)=>{t.flag(this,`_name`,c);let o=Promise.resolve(a).then(n=>(t.flag(this,`object`,n),u.call(this,...e)),e=>{let r=new n(`promise rejected "${t.inspect(e)}" instead of resolving`,{showDiff:!1});throw r.cause=e,r}).catch(e=>{throw Em(e)&&r.stack&&(e.stack=r.stack.replace(r.message,e.message)),e});return mg(i,o,pg(t,this,!!e.length),r,t.flag(this,`soft`))}:u instanceof e.Assertion?o:u}});return o}),t.addProperty(e.Assertion.prototype,`rejects`,function(){let r=Error(`rejects`);t.flag(this,`promise`,`rejects`),t.flag(this,`error`,r);let i=t.flag(this,`vitest-test`),a=t.flag(this,`object`),o=typeof a==`function`?a():a;if(t.flag(this,`poll`))throw SyntaxError(`expect.poll() is not supported in combination with .rejects`);if(typeof o?.then!=`function`)throw TypeError(`You must provide a Promise to expect() when using .rejects, not '${typeof o}'.`);let s=new Proxy(this,{get:(a,c,l)=>{let u=Reflect.get(a,c,l);return typeof u==`function`?(...e)=>{t.flag(this,`_name`,c);let a=Promise.resolve(o).then(e=>{throw new n(`promise resolved "${t.inspect(e)}" instead of rejecting`,{showDiff:!0,expected:Error(`rejected promise`),actual:e})},n=>(t.flag(this,`object`,n),u.call(this,...e))).catch(e=>{throw Em(e)&&r.stack&&(e.stack=r.stack.replace(r.message,e.message)),e});return mg(i,a,pg(t,this,!!e.length),r,t.flag(this,`soft`))}:u instanceof e.Assertion?s:u}});return s})};function vg(e,t){let{replacedExpected:n,replacedActual:r}=To(ai(t,{forceWritable:!0}),ai(e,{forceWritable:!0}));return mo(n,r,{omitAnnotationLines:!0})}function yg(e,t,n){return e.mock.calls.length&&(t+=_.gray(`

Received:

${e.mock.calls.map((t,r)=>{let i=_.bold(`  ${ci(r+1)} ${e.getMockName()} call:

`);return i+=n?vg(n,t):Cr(t).split(`
`).map(e=>`    ${e}`).join(`
`),i+=`
`}).join(`
`)}`)),t+=_.gray(`

Number of calls: ${_.bold(e.mock.calls.length)}
`)}var bg=Object.defineProperty,xg=(e,t,n)=>t in e?bg(e,t,{enumerable:!0,configurable:!0,writable:!0,value:n}):e[t]=n,A=(e,t,n)=>xg(e,typeof t==`symbol`?t:t+``,n),Sg,Cg,wg,Tg,Eg;function e_(e){return e.method!==void 0}var t_;{let e=t_||={};e.create=function(e){return e}}var n_;(function(e){e.parseError=-32700,e.invalidRequest=-32600,e.methodNotFound=-32601,e.invalidParams=-32602,e.internalError=-32603;function t(e){return-32099<=e&&e<=-32e3}e.isServerError=t,e.serverError=function(e){if(!t(e))throw Error(`Invalid range for a server error.`);return e},e.unexpectedServerError=-32e3,e.isApplicationError=function(e){return!0},e.applicationError=function(e){return e},e.genericApplicationError=-320100})(n_||={});var r_=class{constructor(){A(this,`listeners`,new Set),A(this,`event`,e=>(this.listeners.add(e),{dispose:()=>{this.listeners.delete(e)}}))}fire(e){this.listeners.forEach(t=>t(e))}},i_=class{constructor(e){A(this,`_value`),A(this,`eventEmitter`),this._value=e,this.eventEmitter=new r_}get value(){return this._value}set value(e){this._value!==e&&(this._value=e,this.eventEmitter.fire(e))}get onChange(){return this.eventEmitter.event}};function a_(e,t){let n=setTimeout(t,e);return{dispose:()=>clearTimeout(n)}}function o_(e,t,n){return e instanceof Set?(e.add(t),{dispose:()=>e.delete(t)}):(e.set(t,n),{dispose:()=>e.delete(t)})}var s_=class{constructor(){A(this,`_state`,`none`),A(this,`promise`),A(this,`resolve`,()=>{}),A(this,`reject`,()=>{}),this.promise=new Promise((e,t)=>{this.resolve=e,this.reject=t})}get state(){return this._state}};Sg=class{constructor(){A(this,`_unprocessedMessages`,[]),A(this,`_messageListener`),A(this,`id`,Sg.id++),A(this,`_state`,new i_({state:`open`})),A(this,`state`,this._state)}setListener(e){if(this._messageListener=e,e)for(;this._unprocessedMessages.length>0&&this._messageListener!==void 0;){let e=this._unprocessedMessages.shift();this._messageListener(e)}}send(e){return this._sendImpl(e)}_dispatchReceivedMessage(e){this._unprocessedMessages.length===0&&this._messageListener?this._messageListener(e):this._unprocessedMessages.push(e)}_onConnectionClosed(){this._state.value={state:`closed`,error:void 0}}log(e){return new c_(this,e??new l_)}},A(Sg,`id`,0);var c_=class{constructor(e,t){A(this,`baseStream`),A(this,`logger`),this.baseStream=e,this.logger=t}get state(){return this.baseStream.state}setListener(e){e===void 0?this.baseStream.setListener(void 0):this.baseStream.setListener(t=>{this.logger.log(this.baseStream,`incoming`,t),e(t)})}send(e){return this.logger.log(this.baseStream,`outgoing`,e),this.baseStream.send(e)}toString(){return`StreamLogger/${this.baseStream.toString()}`}},l_=class{log(e,t,n){console.log(`${t===`incoming`?`<-`:`->`} [${e.toString()}] ${JSON.stringify(n)}`)}},u_=class e{constructor(e){A(this,`connect`),this.connect=e}mapContext(t){return new e(e=>this.connect(e?d_(e,t):void 0))}};function d_(e,t){return{handleNotification:(n,r)=>e.handleNotification(n,t(r)),handleRequest:(n,r,i)=>e.handleRequest(n,r,t(i))}}var f_=class e{constructor(e,t,n){A(this,`_stream`),A(this,`_listener`),A(this,`_logger`),A(this,`_unprocessedResponses`,new Map),A(this,`_lastUsedRequestId`,0),this._stream=e,this._listener=t,this._logger=n,this._stream.setListener(e=>{e_(e)?e.id===void 0?this._processNotification(e):this._processRequest(e):this._processResponse(e)})}static createChannel(t,n){let r=!1;return new u_(i=>{if(r)throw Error(`A channel to the stream ${t} was already constructed!`);return r=!0,new e(t,i,n)})}get state(){return this._stream.state}async _processNotification(e){if(e.id!==void 0)throw Error();if(!this._listener)this._logger&&this._logger.debug({text:`Notification ignored`,message:e});else try{await this._listener.handleNotification({method:e.method,params:e.params||null})}catch(t){this._logger&&this._logger.warn({text:`Exception was thrown while handling notification: ${t}`,exception:t,message:e})}}async _processRequest(e){if(e.id===void 0)throw Error();let t,n;if(this._listener)try{t=await this._listener.handleRequest({method:e.method,params:e.params||null},e.id)}catch(n){this._logger&&this._logger.warn({text:`Exception was thrown while handling request: ${n}`,message:e,exception:n}),t={error:{code:n_.internalError,message:`An unexpected exception was thrown.`,data:void 0}}}else this._logger&&this._logger.debug({text:`Received request even though not listening for requests`,message:e}),t={error:{code:n_.methodNotFound,message:`This endpoint does not listen for requests or notifications.`,data:void 0}};n=`result`in t?{jsonrpc:`2.0`,id:e.id,result:t.result}:{jsonrpc:`2.0`,id:e.id,error:t.error},await this._stream.send(n)}_processResponse(e){let t=``+e.id,n=this._unprocessedResponses.get(t);n?(this._unprocessedResponses.delete(t),n(e)):this._logger&&this._logger.debug({text:`Got an unexpected response message`,message:e})}_newRequestId(){return this._lastUsedRequestId++}sendRequest(e,t,n){let r={jsonrpc:`2.0`,id:this._newRequestId(),method:e.method,params:e.params||void 0};return n&&n(r.id),new Promise((e,t)=>{let n=``+r.id;this._unprocessedResponses.set(n,n=>{`result`in n?e({result:n.result}):(n.error||t(Error(`Response had neither 'result' nor 'error' field set.`)),e({error:n.error}))}),this._stream.send(r).then(void 0,e=>{this._unprocessedResponses.delete(n),t(e)})})}sendNotification(e,t){let n={jsonrpc:`2.0`,id:void 0,method:e.method,params:e.params||void 0};return this._stream.send(n)}toString(){return`StreamChannel/`+this._stream.toString()}},p_;{let e=p_||={};e.sAny=function(){return{deserializeFromJson:e=>({hasErrors:!1,value:e}),serializeToJson:e=>e}},e.sEmptyObject=function(){return{deserializeFromJson:e=>({hasErrors:!1,value:{}}),serializeToJson:e=>({})}},e.sVoidFromNull=function(){return{deserializeFromJson:e=>({hasErrors:!1,value:void 0}),serializeToJson:e=>null}}}var m_=Symbol(`OptionalMethodNotFound`),h_=class{contextualize(e){return new g_(this,e)}},g_=class extends h_{constructor(e,t){super(),A(this,`underylingTypedChannel`),A(this,`converters`),this.underylingTypedChannel=e,this.converters=t}async request(e,t,n){let r=await this.converters.getSendContext(n);return this.underylingTypedChannel.request(e,t,r)}async notify(e,t,n){let r=await this.converters.getSendContext(n);return this.underylingTypedChannel.notify(e,t,r)}registerNotificationHandler(e,t){return this.underylingTypedChannel.registerNotificationHandler(e,async(e,n)=>await t(e,await this.converters.getNewContext(n)))}registerRequestHandler(e,t){return this.underylingTypedChannel.registerRequestHandler(e,async(e,n,r)=>await t(e,n,await this.converters.getNewContext(r)))}},__=class e extends h_{constructor(e,t={}){super(),A(this,`channelCtor`),A(this,`_requestSender`),A(this,`_handler`,new Map),A(this,`_unknownNotificationHandler`,new Set),A(this,`_timeout`),A(this,`sendExceptionDetails`,!1),A(this,`_logger`),A(this,`listeningDeferred`,new s_),A(this,`onListening`,this.listeningDeferred.promise),A(this,`_requestDidErrorEventEmitter`,new r_),A(this,`onRequestDidError`,this._requestDidErrorEventEmitter.event),this.channelCtor=e,this._logger=t.logger,this.sendExceptionDetails=!!t.sendExceptionDetails,this._timeout=a_(1e3,()=>{this._requestSender||console.warn(`"${this.startListen.name}" has not been called within 1 second after construction of this channel. Did you forget to call it?`,this)})}static fromTransport(t,n={}){return new e(f_.createChannel(t,n.logger),n)}startListen(){if(this._requestSender)throw Error(`"${this.startListen.name}" can be called only once, but it already has been called.`);this._timeout&&=(this._timeout.dispose(),void 0),this._requestSender=this.channelCtor.connect({handleRequest:(e,t,n)=>this.handleRequest(e,t,n),handleNotification:(e,t)=>this.handleNotification(e,t)}),this.listeningDeferred.resolve()}checkChannel(e){if(!e)throw Error(`"${this.startListen.name}" must be called before any messages can be sent or received.`);return!0}async handleRequest(e,t,n){let r=this._handler.get(e.method);if(!r)return this._logger&&this._logger.debug({text:`No request handler for "${e.method}".`,data:{requestObject:e}}),{error:{code:n_.methodNotFound,message:`No request handler for "${e.method}".`,data:{method:e.method}}};if(r.kind!=`request`){let t=`"${e.method}" is registered as notification, but was sent as request.`;return this._logger&&this._logger.debug({text:t,data:{requestObject:e}}),{error:{code:n_.invalidRequest,message:t,data:{method:e.method}}}}let i=r.requestType.paramsSerializer.deserializeFromJson(e.params);if(i.hasErrors){let t=`Got invalid params: ${i.errorMessage}`;return this._logger&&this._logger.debug({text:t,data:{requestObject:e,errorMessage:i.errorMessage}}),{error:{code:n_.invalidParams,message:t,data:{errors:i.errorMessage}}}}{let a=i.value,o;try{let e=await r.handler(a,t,n);if(`error`in e||`errorMessage`in e){let t=e.error?r.requestType.errorSerializer.serializeToJson(e.error):void 0;o={error:{code:e.errorCode||n_.genericApplicationError,message:e.errorMessage||`An error was returned`,data:t}}}else o={result:r.requestType.resultSerializer.serializeToJson(e.ok)}}catch(t){t instanceof y_?o={error:{code:t.code,message:t.message}}:(this._logger&&this._logger.warn({text:`An exception was thrown while handling a request: ${t}.`,exception:t,data:{requestObject:e}}),o={error:{code:n_.unexpectedServerError,message:this.sendExceptionDetails?`An exception was thrown while handling a request: ${t}.`:`Server has thrown an unexpected exception`}})}return o}}async handleNotification(e,t){let n=this._handler.get(e.method);if(!n){for(let t of this._unknownNotificationHandler)t(e);this._unknownNotificationHandler.size===0&&this._logger&&this._logger.debug({text:`Unhandled notification "${e.method}"`,data:{requestObject:e}});return}if(n.kind!=`notification`){this._logger&&this._logger.debug({text:`"${e.method}" is registered as request, but was sent as notification.`,data:{requestObject:e}});return}let r=n.notificationType.paramsSerializer.deserializeFromJson(e.params);if(r.hasErrors){this._logger&&this._logger.debug({text:`Got invalid params: ${r}`,data:{requestObject:e,errorMessage:r.errorMessage}});return}let i=r.value;for(let r of n.handlers)try{r(i,t)}catch(t){this._logger&&this._logger.warn({text:`An exception was thrown while handling a notification: ${t}.`,exception:t,data:{requestObject:e}})}}registerUnknownNotificationHandler(e){return o_(this._unknownNotificationHandler,e)}registerRequestHandler(e,t){if(this._handler.get(e.method))throw Error(`Handler with method "${e.method}" already registered.`);return o_(this._handler,e.method,{kind:`request`,requestType:e,handler:t})}registerNotificationHandler(e,t){let n=this._handler.get(e.method);if(!n)n={kind:`notification`,notificationType:e,handlers:new Set},this._handler.set(e.method,n);else{if(n.kind!==`notification`)throw Error(`Method "${e.method}" was already registered as request handler.`);if(n.notificationType!==e)throw Error(`Method "${e.method}" was registered for a different type.`)}return o_(n.handlers,t)}getRegisteredTypes(){let e=[];for(let t of this._handler.values())t.kind===`notification`?e.push(t.notificationType):t.kind===`request`&&e.push(t.requestType);return e}async request(e,t,n){if(!this.checkChannel(this._requestSender))throw Error(`Impossible`);let r=e.paramsSerializer.serializeToJson(t);v_(r);let i=await this._requestSender.sendRequest({method:e.method,params:r},n);if(`error`in i){if(e.isOptional&&i.error.code===n_.methodNotFound)return m_;let t;if(i.error.data!==void 0){let n=e.errorSerializer.deserializeFromJson(i.error.data);if(n.hasErrors)throw Error(n.errorMessage);t=n.value}else t=void 0;let n=new y_(i.error.message,t,i.error.code);throw this._requestDidErrorEventEmitter.fire({error:n}),n}{let t=e.resultSerializer.deserializeFromJson(i.result);if(t.hasErrors)throw Error(`Could not deserialize response: `+t.errorMessage+`

${JSON.stringify(i,null,2)}`);return t.value}}async notify(e,t,n){if(!this.checkChannel(this._requestSender))throw Error();let r=e.paramsSerializer.serializeToJson(t);v_(r),this._requestSender.sendNotification({method:e.method,params:r},n)}};function v_(e){if(e!==null&&Array.isArray(e)&&typeof e!=`object`)throw Error(`Invalid value! Only null, array and object is allowed.`)}var y_=class e extends Error{constructor(t,n,r=n_.genericApplicationError){super(t),A(this,`data`),A(this,`code`),this.data=n,this.code=r,Object.setPrototypeOf(this,e.prototype)}},b_=class e{constructor(e,t,n,r,i=!1){A(this,`method`),A(this,`paramsSerializer`),A(this,`resultSerializer`),A(this,`errorSerializer`),A(this,`isOptional`),A(this,`kind`,`request`),this.method=e,this.paramsSerializer=t,this.resultSerializer=n,this.errorSerializer=r,this.isOptional=i}withMethod(t){return new e(t,this.paramsSerializer,this.resultSerializer,this.errorSerializer)}optional(){return new e(this.method,this.paramsSerializer,this.resultSerializer,this.errorSerializer,!0)}},x_=class e{constructor(e,t){A(this,`method`),A(this,`paramsSerializer`),A(this,`kind`,`notification`),this.method=e,this.paramsSerializer=t}withMethod(t){return new e(t,this.paramsSerializer)}};function j(e){return new b_((e||{}).method,p_.sAny(),p_.sAny(),p_.sAny())}function M(e){return new x_((e||{}).method,p_.sAny())}var S_=(Cg=Symbol(),wg=class{constructor(e){A(this,`error`),A(this,Cg),this.error=e}},A(wg,`factory`,e=>new wg(e)),wg);function C_(e){let t={};for(let[n,r]of Object.entries(e)){let e=r.method?r.method:n;t[n]=r.withMethod(e)}return t}var w_=class e{constructor(e=[],t,n){A(this,`tags`),A(this,`server`),A(this,`client`),this.tags=e,this.server=t,this.client=n}_onlyDesignTime(){return Error(`This property is not meant to be accessed at runtime`)}get TContractObject(){throw this._onlyDesignTime()}get TClientInterface(){throw this._onlyDesignTime()}get TServerInterface(){throw this._onlyDesignTime()}get TClientHandler(){throw this._onlyDesignTime()}get TServerHandler(){throw this._onlyDesignTime()}get TTags(){throw this._onlyDesignTime()}getInterface(e,t,n,r){let i=this.buildCounterpart(e,n),a=this.registerHandlers(e,t,r,i);return{counterpart:i,dispose:()=>a.dispose()}}buildCounterpart(e,t){let n={};for(let[r,i]of Object.entries(t)){let t;t=i.kind===`request`?i.isOptional?async(t,n)=>{t===void 0&&(t={});try{return await e.request(i,t,n)}catch(e){if(e&&e.code===n_.methodNotFound)return m_;throw e}}:(t,n)=>(t===void 0&&(t={}),e.request(i,t,n)):(t,n)=>(t===void 0&&(t={}),e.notify(i,t,n)),n[r]=t}return n}registerHandlers(e,t,n,r){let i=[];for(let[a,o]of Object.entries(t))if(o.kind===`request`){let t=n[a];if(!t)continue;let s=this.createRequestHandler(r,t);i.push(e.registerRequestHandler(o,s))}else{let t=n[a];t&&i.push(e.registerNotificationHandler(o,(e,n)=>{t(e,{context:n,counterpart:r})}))}return{dispose:()=>i.forEach(e=>e.dispose())}}createRequestHandler(e,t){return async(n,r,i)=>{let a=await t(n,{context:i,counterpart:e,newErr:S_.factory,requestId:r});return a instanceof S_?a.error:{ok:a}}}static getServerFromStream(e,t,n,r){let i=__.fromTransport(t,n),{server:a}=e.getServer(i,r);return i.startListen(),{channel:i,server:a}}static registerServerToStream(e,t,n,r){let i=__.fromTransport(t,n),{client:a}=e.registerServer(i,r);return i.startListen(),{channel:i,client:a}}getServer(e,t){let{counterpart:n,dispose:r}=this.getInterface(e,this.client,this.server,t);return{server:n,dispose:r}}registerServer(e,t){let{counterpart:n,dispose:r}=this.getInterface(e,this.server,this.client,t);return{client:n,dispose:r}}withContext(){return new e(this.tags,this.server,this.client)}},T_=(function(e){return e.Comment=`comment`,e.Imports=`imports`,e.Region=`region`,e})({}),E_=(function(e){return e[e.File=1]=`File`,e[e.Module=2]=`Module`,e[e.Namespace=3]=`Namespace`,e[e.Package=4]=`Package`,e[e.Class=5]=`Class`,e[e.Method=6]=`Method`,e[e.Property=7]=`Property`,e[e.Field=8]=`Field`,e[e.Constructor=9]=`Constructor`,e[e.Enum=10]=`Enum`,e[e.Interface=11]=`Interface`,e[e.Function=12]=`Function`,e[e.Variable=13]=`Variable`,e[e.Constant=14]=`Constant`,e[e.String=15]=`String`,e[e.Number=16]=`Number`,e[e.Boolean=17]=`Boolean`,e[e.Array=18]=`Array`,e[e.Object=19]=`Object`,e[e.Key=20]=`Key`,e[e.Null=21]=`Null`,e[e.EnumMember=22]=`EnumMember`,e[e.Struct=23]=`Struct`,e[e.Event=24]=`Event`,e[e.Operator=25]=`Operator`,e[e.TypeParameter=26]=`TypeParameter`,e})({}),e1=(function(e){return e[e.Deprecated=1]=`Deprecated`,e})({}),t1=(function(e){return e[e.Type=1]=`Type`,e[e.Parameter=2]=`Parameter`,e})({}),n1=(function(e){return e[e.Text=1]=`Text`,e[e.Method=2]=`Method`,e[e.Function=3]=`Function`,e[e.Constructor=4]=`Constructor`,e[e.Field=5]=`Field`,e[e.Variable=6]=`Variable`,e[e.Class=7]=`Class`,e[e.Interface=8]=`Interface`,e[e.Module=9]=`Module`,e[e.Property=10]=`Property`,e[e.Unit=11]=`Unit`,e[e.Value=12]=`Value`,e[e.Enum=13]=`Enum`,e[e.Keyword=14]=`Keyword`,e[e.Snippet=15]=`Snippet`,e[e.Color=16]=`Color`,e[e.File=17]=`File`,e[e.Reference=18]=`Reference`,e[e.Folder=19]=`Folder`,e[e.EnumMember=20]=`EnumMember`,e[e.Constant=21]=`Constant`,e[e.Struct=22]=`Struct`,e[e.Event=23]=`Event`,e[e.Operator=24]=`Operator`,e[e.TypeParameter=25]=`TypeParameter`,e})({}),r1=(function(e){return e[e.Deprecated=1]=`Deprecated`,e})({}),i1=(function(e){return e[e.PlainText=1]=`PlainText`,e[e.Snippet=2]=`Snippet`,e})({}),a1=(function(e){return e[e.Text=1]=`Text`,e[e.Read=2]=`Read`,e[e.Write=3]=`Write`,e})({}),o1=(function(e){return e.Empty=``,e.QuickFix=`quickfix`,e.Refactor=`refactor`,e.RefactorExtract=`refactor.extract`,e.RefactorInline=`refactor.inline`,e.RefactorRewrite=`refactor.rewrite`,e.Source=`source`,e.SourceOrganizeImports=`source.organizeImports`,e.SourceFixAll=`source.fixAll`,e})({}),s1=(function(e){return e[e.Error=1]=`Error`,e[e.Warning=2]=`Warning`,e[e.Information=3]=`Information`,e[e.Hint=4]=`Hint`,e})({}),c1=(function(e){return e[e.Unnecessary=1]=`Unnecessary`,e[e.Deprecated=2]=`Deprecated`,e})({}),l1=(function(e){return e[e.Invoked=1]=`Invoked`,e[e.TriggerCharacter=2]=`TriggerCharacter`,e[e.TriggerForIncompleteCompletions=3]=`TriggerForIncompleteCompletions`,e})({}),u1=(function(e){return e[e.Invoked=1]=`Invoked`,e[e.TriggerCharacter=2]=`TriggerCharacter`,e[e.ContentChange=3]=`ContentChange`,e})({}),d1=(function(e){return e[e.Invoked=1]=`Invoked`,e[e.Automatic=2]=`Automatic`,e})({}),N=class{constructor(e){this.method=e}},f1={textDocumentImplementation:new N(`textDocument/implementation`),textDocumentTypeDefinition:new N(`textDocument/typeDefinition`),textDocumentDocumentColor:new N(`textDocument/documentColor`),textDocumentColorPresentation:new N(`textDocument/colorPresentation`),textDocumentFoldingRange:new N(`textDocument/foldingRange`),textDocumentDeclaration:new N(`textDocument/declaration`),textDocumentSelectionRange:new N(`textDocument/selectionRange`),textDocumentPrepareCallHierarchy:new N(`textDocument/prepareCallHierarchy`),textDocumentSemanticTokensFull:new N(`textDocument/semanticTokens/full`),textDocumentSemanticTokensFullDelta:new N(`textDocument/semanticTokens/full/delta`),textDocumentLinkedEditingRange:new N(`textDocument/linkedEditingRange`),workspaceWillCreateFiles:new N(`workspace/willCreateFiles`),workspaceWillRenameFiles:new N(`workspace/willRenameFiles`),workspaceWillDeleteFiles:new N(`workspace/willDeleteFiles`),textDocumentMoniker:new N(`textDocument/moniker`),textDocumentPrepareTypeHierarchy:new N(`textDocument/prepareTypeHierarchy`),textDocumentInlineValue:new N(`textDocument/inlineValue`),textDocumentInlayHint:new N(`textDocument/inlayHint`),textDocumentDiagnostic:new N(`textDocument/diagnostic`),textDocumentInlineCompletion:new N(`textDocument/inlineCompletion`),textDocumentWillSaveWaitUntil:new N(`textDocument/willSaveWaitUntil`),textDocumentCompletion:new N(`textDocument/completion`),textDocumentHover:new N(`textDocument/hover`),textDocumentSignatureHelp:new N(`textDocument/signatureHelp`),textDocumentDefinition:new N(`textDocument/definition`),textDocumentReferences:new N(`textDocument/references`),textDocumentDocumentHighlight:new N(`textDocument/documentHighlight`),textDocumentDocumentSymbol:new N(`textDocument/documentSymbol`),textDocumentCodeAction:new N(`textDocument/codeAction`),workspaceSymbol:new N(`workspace/symbol`),textDocumentCodeLens:new N(`textDocument/codeLens`),textDocumentDocumentLink:new N(`textDocument/documentLink`),textDocumentFormatting:new N(`textDocument/formatting`),textDocumentRangeFormatting:new N(`textDocument/rangeFormatting`),textDocumentRangesFormatting:new N(`textDocument/rangesFormatting`),textDocumentOnTypeFormatting:new N(`textDocument/onTypeFormatting`),textDocumentRename:new N(`textDocument/rename`),workspaceExecuteCommand:new N(`workspace/executeCommand`),workspaceDidCreateFiles:new N(`workspace/didCreateFiles`),workspaceDidRenameFiles:new N(`workspace/didRenameFiles`),workspaceDidDeleteFiles:new N(`workspace/didDeleteFiles`),workspaceDidChangeConfiguration:new N(`workspace/didChangeConfiguration`),textDocumentDidOpen:new N(`textDocument/didOpen`),textDocumentDidChange:new N(`textDocument/didChange`),textDocumentDidClose:new N(`textDocument/didClose`),textDocumentDidSave:new N(`textDocument/didSave`),textDocumentWillSave:new N(`textDocument/willSave`),workspaceDidChangeWatchedFiles:new N(`workspace/didChangeWatchedFiles`)};(function(e){let t=C_(e.server),n=C_(e.client);return new w_(e.tags||[],t,n)})({server:{textDocumentImplementation:j({method:`textDocument/implementation`}),textDocumentTypeDefinition:j({method:`textDocument/typeDefinition`}),textDocumentDocumentColor:j({method:`textDocument/documentColor`}),textDocumentColorPresentation:j({method:`textDocument/colorPresentation`}),textDocumentFoldingRange:j({method:`textDocument/foldingRange`}),textDocumentDeclaration:j({method:`textDocument/declaration`}),textDocumentSelectionRange:j({method:`textDocument/selectionRange`}),textDocumentPrepareCallHierarchy:j({method:`textDocument/prepareCallHierarchy`}),callHierarchyIncomingCalls:j({method:`callHierarchy/incomingCalls`}),callHierarchyOutgoingCalls:j({method:`callHierarchy/outgoingCalls`}),textDocumentSemanticTokensFull:j({method:`textDocument/semanticTokens/full`}),textDocumentSemanticTokensFullDelta:j({method:`textDocument/semanticTokens/full/delta`}),textDocumentSemanticTokensRange:j({method:`textDocument/semanticTokens/range`}),textDocumentLinkedEditingRange:j({method:`textDocument/linkedEditingRange`}),workspaceWillCreateFiles:j({method:`workspace/willCreateFiles`}),workspaceWillRenameFiles:j({method:`workspace/willRenameFiles`}),workspaceWillDeleteFiles:j({method:`workspace/willDeleteFiles`}),textDocumentMoniker:j({method:`textDocument/moniker`}),textDocumentPrepareTypeHierarchy:j({method:`textDocument/prepareTypeHierarchy`}),typeHierarchySupertypes:j({method:`typeHierarchy/supertypes`}),typeHierarchySubtypes:j({method:`typeHierarchy/subtypes`}),textDocumentInlineValue:j({method:`textDocument/inlineValue`}),textDocumentInlayHint:j({method:`textDocument/inlayHint`}),inlayHintResolve:j({method:`inlayHint/resolve`}),textDocumentDiagnostic:j({method:`textDocument/diagnostic`}),workspaceDiagnostic:j({method:`workspace/diagnostic`}),textDocumentInlineCompletion:j({method:`textDocument/inlineCompletion`}),initialize:j({method:`initialize`}),shutdown:j({method:`shutdown`}),textDocumentWillSaveWaitUntil:j({method:`textDocument/willSaveWaitUntil`}),textDocumentCompletion:j({method:`textDocument/completion`}),completionItemResolve:j({method:`completionItem/resolve`}),textDocumentHover:j({method:`textDocument/hover`}),textDocumentSignatureHelp:j({method:`textDocument/signatureHelp`}),textDocumentDefinition:j({method:`textDocument/definition`}),textDocumentReferences:j({method:`textDocument/references`}),textDocumentDocumentHighlight:j({method:`textDocument/documentHighlight`}),textDocumentDocumentSymbol:j({method:`textDocument/documentSymbol`}),textDocumentCodeAction:j({method:`textDocument/codeAction`}),codeActionResolve:j({method:`codeAction/resolve`}),workspaceSymbol:j({method:`workspace/symbol`}),workspaceSymbolResolve:j({method:`workspaceSymbol/resolve`}),textDocumentCodeLens:j({method:`textDocument/codeLens`}),codeLensResolve:j({method:`codeLens/resolve`}),textDocumentDocumentLink:j({method:`textDocument/documentLink`}),documentLinkResolve:j({method:`documentLink/resolve`}),textDocumentFormatting:j({method:`textDocument/formatting`}),textDocumentRangeFormatting:j({method:`textDocument/rangeFormatting`}),textDocumentRangesFormatting:j({method:`textDocument/rangesFormatting`}),textDocumentOnTypeFormatting:j({method:`textDocument/onTypeFormatting`}),textDocumentRename:j({method:`textDocument/rename`}),textDocumentPrepareRename:j({method:`textDocument/prepareRename`}),workspaceExecuteCommand:j({method:`workspace/executeCommand`}),workspaceDidChangeWorkspaceFolders:M({method:`workspace/didChangeWorkspaceFolders`}),windowWorkDoneProgressCancel:M({method:`window/workDoneProgress/cancel`}),workspaceDidCreateFiles:M({method:`workspace/didCreateFiles`}),workspaceDidRenameFiles:M({method:`workspace/didRenameFiles`}),workspaceDidDeleteFiles:M({method:`workspace/didDeleteFiles`}),notebookDocumentDidOpen:M({method:`notebookDocument/didOpen`}),notebookDocumentDidChange:M({method:`notebookDocument/didChange`}),notebookDocumentDidSave:M({method:`notebookDocument/didSave`}),notebookDocumentDidClose:M({method:`notebookDocument/didClose`}),initialized:M({method:`initialized`}),exit:M({method:`exit`}),workspaceDidChangeConfiguration:M({method:`workspace/didChangeConfiguration`}),textDocumentDidOpen:M({method:`textDocument/didOpen`}),textDocumentDidChange:M({method:`textDocument/didChange`}),textDocumentDidClose:M({method:`textDocument/didClose`}),textDocumentDidSave:M({method:`textDocument/didSave`}),textDocumentWillSave:M({method:`textDocument/willSave`}),workspaceDidChangeWatchedFiles:M({method:`workspace/didChangeWatchedFiles`}),setTrace:M({method:`$/setTrace`}),cancelRequest:M({method:`$/cancelRequest`}),progress:M({method:`$/progress`})},client:{workspaceWorkspaceFolders:j({method:`workspace/workspaceFolders`}).optional(),workspaceConfiguration:j({method:`workspace/configuration`}).optional(),workspaceFoldingRangeRefresh:j({method:`workspace/foldingRange/refresh`}).optional(),windowWorkDoneProgressCreate:j({method:`window/workDoneProgress/create`}).optional(),workspaceSemanticTokensRefresh:j({method:`workspace/semanticTokens/refresh`}).optional(),windowShowDocument:j({method:`window/showDocument`}).optional(),workspaceInlineValueRefresh:j({method:`workspace/inlineValue/refresh`}).optional(),workspaceInlayHintRefresh:j({method:`workspace/inlayHint/refresh`}).optional(),workspaceDiagnosticRefresh:j({method:`workspace/diagnostic/refresh`}).optional(),clientRegisterCapability:j({method:`client/registerCapability`}).optional(),clientUnregisterCapability:j({method:`client/unregisterCapability`}).optional(),windowShowMessageRequest:j({method:`window/showMessageRequest`}).optional(),workspaceCodeLensRefresh:j({method:`workspace/codeLens/refresh`}).optional(),workspaceApplyEdit:j({method:`workspace/applyEdit`}).optional(),windowShowMessage:M({method:`window/showMessage`}),windowLogMessage:M({method:`window/logMessage`}),telemetryEvent:M({method:`telemetry/event`}),textDocumentPublishDiagnostics:M({method:`textDocument/publishDiagnostics`}),logTrace:M({method:`$/logTrace`}),cancelRequest:M({method:`$/cancelRequest`}),progress:M({method:`$/progress`})}}),Tg=class{constructor(){A(this,`_store`,new p1)}dispose(){this._store.dispose()}_register(e){if(e===this)throw Error(`Cannot register a disposable on itself!`);return this._store.add(e)}},A(Tg,`None`,Object.freeze({dispose(){}}));var p1=(Eg=class{constructor(){A(this,`_toDispose`,new Set),A(this,`_isDisposed`,!1)}dispose(){this._isDisposed||(this._isDisposed=!0,this.clear())}clear(){if(this._toDispose.size!==0)try{for(let e of this._toDispose)e.dispose()}finally{this._toDispose.clear()}}add(e){if(!e)return e;if(e===this)throw Error(`Cannot register a disposable on itself!`);return this._isDisposed?Eg.DISABLE_DISPOSED_WARNING||console.warn(Error(`Trying to add a disposable to a DisposableStore that has already been disposed of. The added object will be leaked!`).stack):this._toDispose.add(e),e}},A(Eg,`DISABLE_DISPOSED_WARNING`,!1),Eg);o1.Empty,o1.QuickFix,o1.Refactor,o1.RefactorExtract,o1.RefactorInline,o1.RefactorRewrite,o1.Source,o1.SourceOrganizeImports,o1.SourceFixAll,o.CodeActionTriggerType.Invoke,d1.Invoked,o.CodeActionTriggerType.Auto,d1.Automatic,n1.Text,o.CompletionItemKind.Text,n1.Method,o.CompletionItemKind.Method,n1.Function,o.CompletionItemKind.Function,n1.Constructor,o.CompletionItemKind.Constructor,n1.Field,o.CompletionItemKind.Field,n1.Variable,o.CompletionItemKind.Variable,n1.Class,o.CompletionItemKind.Class,n1.Interface,o.CompletionItemKind.Interface,n1.Module,o.CompletionItemKind.Module,n1.Property,o.CompletionItemKind.Property,n1.Unit,o.CompletionItemKind.Unit,n1.Value,o.CompletionItemKind.Value,n1.Enum,o.CompletionItemKind.Enum,n1.Keyword,o.CompletionItemKind.Keyword,n1.Snippet,o.CompletionItemKind.Snippet,n1.Color,o.CompletionItemKind.Color,n1.File,o.CompletionItemKind.File,n1.Reference,o.CompletionItemKind.Reference,n1.Folder,o.CompletionItemKind.Folder,n1.EnumMember,o.CompletionItemKind.EnumMember,n1.Constant,o.CompletionItemKind.Constant,n1.Struct,o.CompletionItemKind.Struct,n1.Event,o.CompletionItemKind.Event,n1.Operator,o.CompletionItemKind.Operator,n1.TypeParameter,o.CompletionItemKind.TypeParameter,r1.Deprecated,o.CompletionItemTag.Deprecated,o.CompletionTriggerKind.Invoke,l1.Invoked,o.CompletionTriggerKind.TriggerCharacter,l1.TriggerCharacter,o.CompletionTriggerKind.TriggerForIncompleteCompletions,l1.TriggerForIncompleteCompletions,i1.Snippet,o.CompletionItemInsertTextRule.InsertAsSnippet,E_.File,o.SymbolKind.File,E_.Module,o.SymbolKind.Module,E_.Namespace,o.SymbolKind.Namespace,E_.Package,o.SymbolKind.Package,E_.Class,o.SymbolKind.Class,E_.Method,o.SymbolKind.Method,E_.Property,o.SymbolKind.Property,E_.Field,o.SymbolKind.Field,E_.Constructor,o.SymbolKind.Constructor,E_.Enum,o.SymbolKind.Enum,E_.Interface,o.SymbolKind.Interface,E_.Function,o.SymbolKind.Function,E_.Variable,o.SymbolKind.Variable,E_.Constant,o.SymbolKind.Constant,E_.String,o.SymbolKind.String,E_.Number,o.SymbolKind.Number,E_.Boolean,o.SymbolKind.Boolean,E_.Array,o.SymbolKind.Array,E_.Object,o.SymbolKind.Object,E_.Key,o.SymbolKind.Key,E_.Null,o.SymbolKind.Null,E_.EnumMember,o.SymbolKind.EnumMember,E_.Struct,o.SymbolKind.Struct,E_.Event,o.SymbolKind.Event,E_.Operator,o.SymbolKind.Operator,E_.TypeParameter,o.SymbolKind.TypeParameter,e1.Deprecated,o.SymbolTag.Deprecated,a1.Text,o.DocumentHighlightKind.Text,a1.Read,o.DocumentHighlightKind.Read,a1.Write,o.DocumentHighlightKind.Write,T_.Comment,o.FoldingRangeKind.Comment,T_.Imports,o.FoldingRangeKind.Imports,T_.Region,o.FoldingRangeKind.Region,r.Error,s1.Error,r.Warning,s1.Warning,r.Info,s1.Information,r.Hint,s1.Hint,s1.Error,r.Error,s1.Warning,r.Warning,s1.Information,r.Info,s1.Hint,r.Hint,c1.Unnecessary,a.Unnecessary,c1.Deprecated,a.Deprecated,o.SignatureHelpTriggerKind.Invoke,u1.Invoked,o.SignatureHelpTriggerKind.TriggerCharacter,u1.TriggerCharacter,o.SignatureHelpTriggerKind.ContentChange,u1.ContentChange,t1.Type,o.InlayHintKind.Type,t1.Parameter,o.InlayHintKind.Parameter,new Map([...Object.values(f1)].map(e=>[e.method,e])),typeof WebSocket<`u`||(typeof MozWebSocket<`u`?MozWebSocket:typeof global<`u`?global.WebSocket||global.MozWebSocket:typeof window<`u`?window.WebSocket||window.MozWebSocket:typeof self<`u`&&(self.WebSocket||self.MozWebSocket));var m1={},h1={},g1=class e{static getOrCreate(t){return h1[t]||(h1[t]=new e(t)),h1[t]}constructor(e){this._languageId=e,this._loadingTriggered=!1,this._lazyLoadPromise=new Promise((e,t)=>{this._lazyLoadPromiseResolve=e,this._lazyLoadPromiseReject=t})}load(){return this._loadingTriggered||(this._loadingTriggered=!0,m1[this._languageId].loader().then(e=>this._lazyLoadPromiseResolve(e),e=>this._lazyLoadPromiseReject(e))),this._lazyLoadPromise}};function P(e){let t=e.id;m1[t]=e,o.register(e);let n=g1.getOrCreate(t);o.registerTokensProviderFactory(t,{create:async()=>(await n.load()).language}),o.onLanguageEncountered(t,async()=>{let e=await n.load();o.setLanguageConfiguration(t,e.conf)})}P({id:`abap`,extensions:[`.abap`],aliases:[`abap`,`ABAP`],loader:()=>l(()=>import(`./abap-08VXUWAP.js`),[])}),P({id:`apex`,extensions:[`.cls`],aliases:[`Apex`,`apex`],mimetypes:[`text/x-apex-source`,`text/x-apex`],loader:()=>l(()=>import(`./apex-BWPQTe0t.js`),[])}),P({id:`azcli`,extensions:[`.azcli`],aliases:[`Azure CLI`,`azcli`],loader:()=>l(()=>import(`./azcli-Bc_sGQ0U.js`),[])}),P({id:`bat`,extensions:[`.bat`,`.cmd`],aliases:[`Batch`,`bat`],loader:()=>l(()=>import(`./bat-i0X4ZdIN.js`),[])}),P({id:`bicep`,extensions:[`.bicep`],aliases:[`Bicep`],loader:()=>l(()=>import(`./bicep-dWFmsjvo.js`),[])}),P({id:`cameligo`,extensions:[`.mligo`],aliases:[`Cameligo`],loader:()=>l(()=>import(`./cameligo-DMUM7wLl.js`),[])}),P({id:`clojure`,extensions:[`.clj`,`.cljs`,`.cljc`,`.edn`],aliases:[`clojure`,`Clojure`],loader:()=>l(()=>import(`./clojure-Cm7r79vr.js`),[])}),P({id:`coffeescript`,extensions:[`.coffee`],aliases:[`CoffeeScript`,`coffeescript`,`coffee`],mimetypes:[`text/x-coffeescript`,`text/coffeescript`],loader:()=>l(()=>import(`./coffee-Ba7i2nA0.js`),[])}),P({id:`c`,extensions:[`.c`,`.h`],aliases:[`C`,`c`],loader:()=>l(()=>import(`./cpp-C7h46wYY.js`),[])}),P({id:`cpp`,extensions:[`.cpp`,`.cc`,`.cxx`,`.hpp`,`.hh`,`.hxx`],aliases:[`C++`,`Cpp`,`cpp`],loader:()=>l(()=>import(`./cpp-C7h46wYY.js`),[])}),P({id:`csharp`,extensions:[`.cs`,`.csx`,`.cake`],aliases:[`C#`,`csharp`],loader:()=>l(()=>import(`./csharp-BKxtCVv1.js`),[])}),P({id:`csp`,extensions:[`.csp`],aliases:[`CSP`,`csp`],loader:()=>l(()=>import(`./csp-bTuwJoIa.js`),[])}),P({id:`css`,extensions:[`.css`],aliases:[`CSS`,`css`],mimetypes:[`text/css`],loader:()=>l(()=>import(`./css-DIMkf-bt.js`),[])}),P({id:`cypher`,extensions:[`.cypher`,`.cyp`],aliases:[`Cypher`,`OpenCypher`],loader:()=>l(()=>import(`./cypher-CVaqCwHa.js`),[])}),P({id:`dart`,extensions:[`.dart`],aliases:[`Dart`,`dart`],mimetypes:[`text/x-dart-source`,`text/x-dart`],loader:()=>l(()=>import(`./dart-onAF5SnQ.js`),[])}),P({id:`dockerfile`,extensions:[`.dockerfile`],filenames:[`Dockerfile`],aliases:[`Dockerfile`],loader:()=>l(()=>import(`./dockerfile-DZFCIeNp.js`),[])}),P({id:`ecl`,extensions:[`.ecl`],aliases:[`ECL`,`Ecl`,`ecl`],loader:()=>l(()=>import(`./ecl-94qehhXe.js`),[])}),P({id:`elixir`,extensions:[`.ex`,`.exs`],aliases:[`Elixir`,`elixir`,`ex`],loader:()=>l(()=>import(`./elixir-DLKbichz.js`),[])}),P({id:`flow9`,extensions:[`.flow`],aliases:[`Flow9`,`Flow`,`flow9`,`flow`],loader:()=>l(()=>import(`./flow9-C5_-GSwl.js`),[])}),P({id:`fsharp`,extensions:[`.fs`,`.fsi`,`.ml`,`.mli`,`.fsx`,`.fsscript`],aliases:[`F#`,`FSharp`,`fsharp`],loader:()=>l(()=>import(`./fsharp-C8Ef5oNN.js`),[])}),P({id:`freemarker2`,extensions:[`.ftl`,`.ftlh`,`.ftlx`],aliases:[`FreeMarker2`,`Apache FreeMarker2`],loader:()=>l(()=>import(`./freemarker2-Bf3f6YnD.js`).then(e=>e.TagAutoInterpolationDollar),__vite__mapDeps([0,1,2]))}),P({id:`freemarker2.tag-angle.interpolation-dollar`,aliases:[`FreeMarker2 (Angle/Dollar)`,`Apache FreeMarker2 (Angle/Dollar)`],loader:()=>l(()=>import(`./freemarker2-Bf3f6YnD.js`).then(e=>e.TagAngleInterpolationDollar),__vite__mapDeps([0,1,2]))}),P({id:`freemarker2.tag-bracket.interpolation-dollar`,aliases:[`FreeMarker2 (Bracket/Dollar)`,`Apache FreeMarker2 (Bracket/Dollar)`],loader:()=>l(()=>import(`./freemarker2-Bf3f6YnD.js`).then(e=>e.TagBracketInterpolationDollar),__vite__mapDeps([0,1,2]))}),P({id:`freemarker2.tag-angle.interpolation-bracket`,aliases:[`FreeMarker2 (Angle/Bracket)`,`Apache FreeMarker2 (Angle/Bracket)`],loader:()=>l(()=>import(`./freemarker2-Bf3f6YnD.js`).then(e=>e.TagAngleInterpolationBracket),__vite__mapDeps([0,1,2]))}),P({id:`freemarker2.tag-bracket.interpolation-bracket`,aliases:[`FreeMarker2 (Bracket/Bracket)`,`Apache FreeMarker2 (Bracket/Bracket)`],loader:()=>l(()=>import(`./freemarker2-Bf3f6YnD.js`).then(e=>e.TagBracketInterpolationBracket),__vite__mapDeps([0,1,2]))}),P({id:`freemarker2.tag-auto.interpolation-dollar`,aliases:[`FreeMarker2 (Auto/Dollar)`,`Apache FreeMarker2 (Auto/Dollar)`],loader:()=>l(()=>import(`./freemarker2-Bf3f6YnD.js`).then(e=>e.TagAutoInterpolationDollar),__vite__mapDeps([0,1,2]))}),P({id:`freemarker2.tag-auto.interpolation-bracket`,aliases:[`FreeMarker2 (Auto/Bracket)`,`Apache FreeMarker2 (Auto/Bracket)`],loader:()=>l(()=>import(`./freemarker2-Bf3f6YnD.js`).then(e=>e.TagAutoInterpolationBracket),__vite__mapDeps([0,1,2]))}),P({id:`go`,extensions:[`.go`],aliases:[`Go`],loader:()=>l(()=>import(`./go-C-y9NEjX.js`),[])}),P({id:`graphql`,extensions:[`.graphql`,`.gql`],aliases:[`GraphQL`,`graphql`,`gql`],mimetypes:[`application/graphql`],loader:()=>l(()=>import(`./graphql-fmXr3nnJ.js`),[])}),P({id:`handlebars`,extensions:[`.handlebars`,`.hbs`],aliases:[`Handlebars`,`handlebars`,`hbs`],mimetypes:[`text/x-handlebars-template`],loader:()=>l(()=>import(`./handlebars-CcWNDO6j.js`),__vite__mapDeps([3,1,2]))}),P({id:`hcl`,extensions:[`.tf`,`.tfvars`,`.hcl`],aliases:[`Terraform`,`tf`,`HCL`,`hcl`],loader:()=>l(()=>import(`./hcl-CpzslTdj.js`),[])}),P({id:`html`,extensions:[`.html`,`.htm`,`.shtml`,`.xhtml`,`.mdoc`,`.jsp`,`.asp`,`.aspx`,`.jshtm`],aliases:[`HTML`,`htm`,`html`,`xhtml`],mimetypes:[`text/html`,`text/x-jshtm`,`text/template`,`text/ng-template`],loader:()=>l(()=>import(`./html-CsOsdYiq.js`),__vite__mapDeps([4,1,2]))}),P({id:`ini`,extensions:[`.ini`,`.properties`,`.gitconfig`],filenames:[`config`,`.gitattributes`,`.gitconfig`,`.editorconfig`],aliases:[`Ini`,`ini`],loader:()=>l(()=>import(`./ini-rItnaP01.js`),[])}),P({id:`java`,extensions:[`.java`,`.jav`],aliases:[`Java`,`java`],mimetypes:[`text/x-java-source`,`text/x-java`],loader:()=>l(()=>import(`./java-BEtHBSE6.js`),[])}),P({id:`javascript`,extensions:[`.js`,`.es6`,`.jsx`,`.mjs`,`.cjs`],firstLine:`^#!.*\\bnode`,filenames:[`jakefile`],aliases:[`JavaScript`,`javascript`,`js`],mimetypes:[`text/javascript`],loader:()=>l(()=>import(`./javascript-DS8uVmM6.js`),__vite__mapDeps([5,6,1,2]))}),P({id:`julia`,extensions:[`.jl`],aliases:[`julia`,`Julia`],loader:()=>l(()=>import(`./julia-Bri6UV-V.js`),[])}),P({id:`kotlin`,extensions:[`.kt`,`.kts`],aliases:[`Kotlin`,`kotlin`],mimetypes:[`text/x-kotlin-source`,`text/x-kotlin`],loader:()=>l(()=>import(`./kotlin-BOotOW0E.js`),[])}),P({id:`less`,extensions:[`.less`],aliases:[`Less`,`less`],mimetypes:[`text/x-less`,`text/less`],loader:()=>l(()=>import(`./less-B9JPFI3C.js`),[])}),P({id:`lexon`,extensions:[`.lex`],aliases:[`Lexon`],loader:()=>l(()=>import(`./lexon-CfSJPG6W.js`),[])}),P({id:`lua`,extensions:[`.lua`],aliases:[`Lua`,`lua`],loader:()=>l(()=>import(`./lua-CsQS60Ue.js`),[])}),P({id:`liquid`,extensions:[`.liquid`,`.html.liquid`],aliases:[`Liquid`,`liquid`],mimetypes:[`application/liquid`],loader:()=>l(()=>import(`./liquid-ifDS2x9G.js`),__vite__mapDeps([7,1,2]))}),P({id:`m3`,extensions:[`.m3`,`.i3`,`.mg`,`.ig`],aliases:[`Modula-3`,`Modula3`,`modula3`,`m3`],loader:()=>l(()=>import(`./m3-D-oSqn_W.js`),[])}),P({id:`markdown`,extensions:[`.md`,`.markdown`,`.mdown`,`.mkdn`,`.mkd`,`.mdwn`,`.mdtxt`,`.mdtext`],aliases:[`Markdown`,`markdown`],loader:()=>l(()=>import(`./markdown-Cimd5fb3.js`),[])}),P({id:`mdx`,extensions:[`.mdx`],aliases:[`MDX`,`mdx`],loader:()=>l(()=>import(`./mdx-C0-QAkH3.js`),__vite__mapDeps([8,1,2]))}),P({id:`mips`,extensions:[`.s`],aliases:[`MIPS`,`MIPS-V`],mimetypes:[`text/x-mips`,`text/mips`,`text/plaintext`],loader:()=>l(()=>import(`./mips-CIPQ_RoX.js`),[])}),P({id:`msdax`,extensions:[`.dax`,`.msdax`],aliases:[`DAX`,`MSDAX`],loader:()=>l(()=>import(`./msdax-DauUninz.js`),[])}),P({id:`mysql`,extensions:[],aliases:[`MySQL`,`mysql`],loader:()=>l(()=>import(`./mysql-SOo6toE5.js`),[])}),P({id:`objective-c`,extensions:[`.m`],aliases:[`Objective-C`],loader:()=>l(()=>import(`./objective-c-FvmIjYaQ.js`),[])}),P({id:`pascal`,extensions:[`.pas`,`.p`,`.pp`],aliases:[`Pascal`,`pas`],mimetypes:[`text/x-pascal-source`,`text/x-pascal`],loader:()=>l(()=>import(`./pascal-DrH0SRf2.js`),[])}),P({id:`pascaligo`,extensions:[`.ligo`],aliases:[`Pascaligo`,`ligo`],loader:()=>l(()=>import(`./pascaligo-D-ptJ9y-.js`),[])}),P({id:`perl`,extensions:[`.pl`,`.pm`],aliases:[`Perl`,`pl`],loader:()=>l(()=>import(`./perl-oz_6vUea.js`),[])}),P({id:`pgsql`,extensions:[],aliases:[`PostgreSQL`,`postgres`,`pg`,`postgre`],loader:()=>l(()=>import(`./pgsql-DTj74zXo.js`),[])}),P({id:`php`,extensions:[`.php`,`.php4`,`.php5`,`.phtml`,`.ctp`],aliases:[`PHP`,`php`],mimetypes:[`application/x-php`],loader:()=>l(()=>import(`./php-nr791fC2.js`),[])}),P({id:`pla`,extensions:[`.pla`],loader:()=>l(()=>import(`./pla-CopQ2nXW.js`),[])}),P({id:`postiats`,extensions:[`.dats`,`.sats`,`.hats`],aliases:[`ATS`,`ATS/Postiats`],loader:()=>l(()=>import(`./postiats-43DmfD33.js`),[])}),P({id:`powerquery`,extensions:[`.pq`,`.pqm`],aliases:[`PQ`,`M`,`Power Query`,`Power Query M`],loader:()=>l(()=>import(`./powerquery-D3hlyOfw.js`),[])}),P({id:`powershell`,extensions:[`.ps1`,`.psm1`,`.psd1`],aliases:[`PowerShell`,`powershell`,`ps`,`ps1`],loader:()=>l(()=>import(`./powershell-DmHpPYUd.js`),[])}),P({id:`proto`,extensions:[`.proto`],aliases:[`protobuf`,`Protocol Buffers`],loader:()=>l(()=>import(`./protobuf-C531GsRP.js`),[])}),P({id:`pug`,extensions:[`.jade`,`.pug`],aliases:[`Pug`,`Jade`,`jade`],loader:()=>l(()=>import(`./pug-Z5eAx3Zn.js`),[])}),P({id:`python`,extensions:[`.py`,`.rpy`,`.pyw`,`.cpy`,`.gyp`,`.gypi`],aliases:[`Python`,`py`],firstLine:`^#!/.*\\bpython[0-9.-]*\\b`,loader:()=>l(()=>import(`./python-DIyzAYNS.js`),__vite__mapDeps([9,1,2]))}),P({id:`qsharp`,extensions:[`.qs`],aliases:[`Q#`,`qsharp`],loader:()=>l(()=>import(`./qsharp-DkqhCAOL.js`),[])}),P({id:`r`,extensions:[`.r`,`.rhistory`,`.rmd`,`.rprofile`,`.rt`],aliases:[`R`,`r`],loader:()=>l(()=>import(`./r-BwWrilGY.js`),[])}),P({id:`razor`,extensions:[`.cshtml`],aliases:[`Razor`,`razor`],mimetypes:[`text/x-cshtml`],loader:()=>l(()=>import(`./razor-8dcufk_L.js`),__vite__mapDeps([10,1,2]))}),P({id:`redis`,extensions:[`.redis`],aliases:[`redis`],loader:()=>l(()=>import(`./redis-ClamHrr6.js`),[])}),P({id:`redshift`,extensions:[],aliases:[`Redshift`,`redshift`],loader:()=>l(()=>import(`./redshift-DT7zqm-g.js`),[])}),P({id:`restructuredtext`,extensions:[`.rst`],aliases:[`reStructuredText`,`restructuredtext`],loader:()=>l(()=>import(`./restructuredtext-BYgofb2h.js`),[])}),P({id:`ruby`,extensions:[`.rb`,`.rbx`,`.rjs`,`.gemspec`,`.pp`],filenames:[`rakefile`,`Gemfile`],aliases:[`Ruby`,`rb`],loader:()=>l(()=>import(`./ruby-DezsRK8O.js`),[])}),P({id:`rust`,extensions:[`.rs`,`.rlib`],aliases:[`Rust`,`rust`],loader:()=>l(()=>import(`./rust-DdL9SqIa.js`),[])}),P({id:`sb`,extensions:[`.sb`],aliases:[`Small Basic`,`sb`],loader:()=>l(()=>import(`./sb-CcwsVR0C.js`),[])}),P({id:`scala`,extensions:[`.scala`,`.sc`,`.sbt`],aliases:[`Scala`,`scala`,`SBT`,`Sbt`,`sbt`,`Dotty`,`dotty`],mimetypes:[`text/x-scala-source`,`text/x-scala`,`text/x-sbt`,`text/x-dotty`],loader:()=>l(()=>import(`./scala-DHpiXF5c.js`),[])}),P({id:`scheme`,extensions:[`.scm`,`.ss`,`.sch`,`.rkt`],aliases:[`scheme`,`Scheme`],loader:()=>l(()=>import(`./scheme-BeGwcela.js`),[])}),P({id:`scss`,extensions:[`.scss`],aliases:[`Sass`,`sass`,`scss`],mimetypes:[`text/x-scss`,`text/scss`],loader:()=>l(()=>import(`./scss-gp-XZpBa.js`),[])}),P({id:`shell`,extensions:[`.sh`,`.bash`],aliases:[`Shell`,`sh`],loader:()=>l(()=>import(`./shell-CC2rA5mh.js`),[])}),P({id:`sol`,extensions:[`.sol`],aliases:[`sol`,`solidity`,`Solidity`],loader:()=>l(()=>import(`./solidity-BEEn4gHE.js`),[])}),P({id:`aes`,extensions:[`.aes`],aliases:[`aes`,`sophia`,`Sophia`],loader:()=>l(()=>import(`./sophia-CRfGWb83.js`),[])}),P({id:`sparql`,extensions:[`.rq`],aliases:[`sparql`,`SPARQL`],loader:()=>l(()=>import(`./sparql-D_Lu-MrJ.js`),[])}),P({id:`sql`,extensions:[`.sql`],aliases:[`SQL`],loader:()=>l(()=>import(`./sql-NEE52Syq.js`),[])}),P({id:`st`,extensions:[`.st`,`.iecst`,`.iecplc`,`.lc3lib`,`.TcPOU`,`.TcDUT`,`.TcGVL`,`.TcIO`],aliases:[`StructuredText`,`scl`,`stl`],loader:()=>l(()=>import(`./st-DbInun42.js`),[])}),P({id:`swift`,aliases:[`Swift`,`swift`],extensions:[`.swift`],mimetypes:[`text/swift`],loader:()=>l(()=>import(`./swift-Bxkupp3x.js`),[])}),P({id:`systemverilog`,extensions:[`.sv`,`.svh`],aliases:[`SV`,`sv`,`SystemVerilog`,`systemverilog`],loader:()=>l(()=>import(`./systemverilog-Bz4Y3fRF.js`),[])}),P({id:`verilog`,extensions:[`.v`,`.vh`],aliases:[`V`,`v`,`Verilog`,`verilog`],loader:()=>l(()=>import(`./systemverilog-Bz4Y3fRF.js`),[])}),P({id:`tcl`,extensions:[`.tcl`],aliases:[`tcl`,`Tcl`,`tcltk`,`TclTk`,`tcl/tk`,`Tcl/Tk`],loader:()=>l(()=>import(`./tcl-DISqw1ZD.js`),[])}),P({id:`twig`,extensions:[`.twig`],aliases:[`Twig`,`twig`],mimetypes:[`text/x-twig`],loader:()=>l(()=>import(`./twig-De2hgUGE.js`),[])}),P({id:`typescript`,extensions:[`.ts`,`.tsx`,`.cts`,`.mts`],aliases:[`TypeScript`,`ts`,`typescript`],mimetypes:[`text/typescript`],loader:()=>l(()=>import(`./typescript-BmMKbpGz.js`),__vite__mapDeps([11,6,1,2]))}),P({id:`typespec`,extensions:[`.tsp`],aliases:[`TypeSpec`],loader:()=>l(()=>import(`./typespec-BDlM0cWx.js`),[])}),P({id:`vb`,extensions:[`.vb`],aliases:[`Visual Basic`,`vb`],loader:()=>l(()=>import(`./vb-DV3o63ZY.js`),[])}),P({id:`wgsl`,extensions:[`.wgsl`],aliases:[`WebGPU Shading Language`,`WGSL`,`wgsl`],loader:()=>l(()=>import(`./wgsl-DpFanUEy.js`),[])}),P({id:`xml`,extensions:[`.xml`,`.xsd`,`.dtd`,`.ascx`,`.csproj`,`.config`,`.props`,`.targets`,`.wxi`,`.wxl`,`.wxs`,`.xaml`,`.svg`,`.svgz`,`.opf`,`.xslt`,`.xsl`],firstLine:`(\\<\\?xml.*)|(\\<svg)|(\\<\\!doctype\\s+svg)`,aliases:[`XML`,`xml`],mimetypes:[`text/xml`,`application/xml`,`application/xaml+xml`,`application/xml-dtd`],loader:()=>l(()=>import(`./xml-pt25-HDV.js`),__vite__mapDeps([12,1,2]))}),P({id:`yaml`,extensions:[`.yaml`,`.yml`],aliases:[`YAML`,`yaml`,`YML`,`yml`],mimetypes:[`application/x-yaml`,`text/x-yaml`],loader:()=>l(()=>import(`./yaml-BI_CPO5a.js`),__vite__mapDeps([13,1,2]))});var _1=class{constructor(e,t,n){this._onDidChange=new s,this._languageId=e,this.setOptions(t),this.setModeConfiguration(n)}get onDidChange(){return this._onDidChange.event}get languageId(){return this._languageId}get modeConfiguration(){return this._modeConfiguration}get diagnosticsOptions(){return this.options}get options(){return this._options}setOptions(e){this._options=e||Object.create(null),this._onDidChange.fire(this)}setDiagnosticsOptions(e){this.setOptions(e)}setModeConfiguration(e){this._modeConfiguration=e||Object.create(null),this._onDidChange.fire(this)}},v1={validate:!0,lint:{compatibleVendorPrefixes:`ignore`,vendorPrefix:`warning`,duplicateProperties:`warning`,emptyRules:`warning`,importStatement:`ignore`,boxModel:`ignore`,universalSelector:`ignore`,zeroUnits:`ignore`,fontFaceProperties:`warning`,hexColorLength:`error`,argumentsInColorFunction:`error`,unknownProperties:`warning`,ieHack:`ignore`,unknownVendorSpecificProperties:`ignore`,propertyIgnoredDueToDisplay:`warning`,important:`ignore`,float:`ignore`,idSelector:`ignore`},data:{useDefaultDataProvider:!0},format:{newlineBetweenSelectors:!0,newlineBetweenRules:!0,spaceAroundSelectorSeparator:!1,braceStyle:`collapse`,maxPreserveNewLines:void 0,preserveNewLines:!0}},y1={completionItems:!0,hovers:!0,documentSymbols:!0,definitions:!0,references:!0,documentHighlights:!0,rename:!0,colors:!0,foldingRanges:!0,diagnostics:!0,selectionRanges:!0,documentFormattingEdits:!0,documentRangeFormattingEdits:!0},b1=new _1(`css`,v1,y1),x1=new _1(`scss`,v1,y1),S1=new _1(`less`,v1,y1);function C1(){return l(()=>import(`./cssMode-BtQ_v--S.js`),__vite__mapDeps([14,15,1,2,16,17,18]))}o.onLanguage(`less`,()=>{C1().then(e=>e.setupMode(S1))}),o.onLanguage(`scss`,()=>{C1().then(e=>e.setupMode(x1))}),o.onLanguage(`css`,()=>{C1().then(e=>e.setupMode(b1))});var w1=class{constructor(e,t,n){this._onDidChange=new s,this._languageId=e,this.setOptions(t),this.setModeConfiguration(n)}get onDidChange(){return this._onDidChange.event}get languageId(){return this._languageId}get options(){return this._options}get modeConfiguration(){return this._modeConfiguration}setOptions(e){this._options=e||Object.create(null),this._onDidChange.fire(this)}setModeConfiguration(e){this._modeConfiguration=e||Object.create(null),this._onDidChange.fire(this)}},T1={format:{tabSize:4,insertSpaces:!1,wrapLineLength:120,unformatted:`default": "a, abbr, acronym, b, bdo, big, br, button, cite, code, dfn, em, i, img, input, kbd, label, map, object, q, samp, select, small, span, strong, sub, sup, textarea, tt, var`,contentUnformatted:`pre`,indentInnerHtml:!1,preserveNewLines:!0,maxPreserveNewLines:void 0,indentHandlebars:!1,endWithNewline:!1,extraLiners:`head, body, /html`,wrapAttributes:`auto`},suggest:{},data:{useDefaultDataProvider:!0}};function E1(e){return{completionItems:!0,hovers:!0,documentSymbols:!0,links:!0,documentHighlights:!0,rename:!0,colors:!0,foldingRanges:!0,selectionRanges:!0,diagnostics:e===e0,documentFormattingEdits:e===e0,documentRangeFormattingEdits:e===e0}}var e0=`html`,t0=`handlebars`,n0=`razor`;r0(e0,T1,E1(e0)).defaults,r0(t0,T1,E1(t0)).defaults,r0(n0,T1,E1(n0)).defaults;function r0(e,t=T1,n=E1(e)){let r=new w1(e,t,n),i,a=o.onLanguage(e,async()=>{i=(await l(()=>import(`./htmlMode-DZJuvCqc.js`),__vite__mapDeps([19,15,1,2,16,17,18]))).setupMode(r)});return{defaults:r,dispose(){a.dispose(),i?.dispose(),i=void 0}}}var i0=new class{constructor(e,t,n){this._onDidChange=new s,this._languageId=e,this.setDiagnosticsOptions(t),this.setModeConfiguration(n)}get onDidChange(){return this._onDidChange.event}get languageId(){return this._languageId}get modeConfiguration(){return this._modeConfiguration}get diagnosticsOptions(){return this._diagnosticsOptions}setDiagnosticsOptions(e){this._diagnosticsOptions=e||Object.create(null),this._onDidChange.fire(this)}setModeConfiguration(e){this._modeConfiguration=e||Object.create(null),this._onDidChange.fire(this)}}(`json`,{validate:!0,allowComments:!0,schemas:[],enableSchemaRequest:!1,schemaRequest:`warning`,schemaValidation:`warning`,comments:`error`,trailingCommas:`error`},{documentFormattingEdits:!0,documentRangeFormattingEdits:!0,completionItems:!0,hovers:!0,documentSymbols:!0,tokens:!0,colors:!0,foldingRanges:!0,diagnostics:!0,selectionRanges:!0});o.register({id:`json`,extensions:[`.json`,`.bowerrc`,`.jshintrc`,`.jscsrc`,`.eslintrc`,`.babelrc`,`.har`],aliases:[`JSON`,`json`],mimetypes:[`application/json`]}),o.onLanguage(`json`,()=>{l(()=>import(`./jsonMode-6iBB6DJ-.js`),__vite__mapDeps([20,15,1,2,16,17,18])).then(e=>e.setupMode(i0))});var a0=`__monacoFindWidgetTabIndexPatchApplied`,o0=`__monacoFindWidgetOriginalTabIndex`;function s0(e,t){let n=e?._domNode;if(!n)return;let r=n.querySelectorAll(`input, textarea, [tabindex], [role="button"], [role="checkbox"]`);for(let e of r)if(e instanceof HTMLElement){if(t){if(!(o0 in e.dataset))continue;let t=e.dataset[o0];t===``?e.removeAttribute(`tabindex`):e.tabIndex=Number(t),delete e.dataset[o0]}else o0 in e.dataset||(e.dataset[o0]=e.getAttribute(`tabindex`)??``),e.tabIndex=-1}}if(!c[a0]){let e=c.prototype._reveal,t=c.prototype._hide;c.prototype._reveal=function(...t){e.apply(this,t),s0(this,!0)},c.prototype._hide=function(...e){t.apply(this,e),s0(this,!1)},c[a0]=!0}var c0=class{ready;worker;pending=new Map;nextRequestId=1;resolveReady;rejectReady;terminalError;analysisInFlight=!1;queuedAnalysis;constructor(){this.ready=new Promise((e,t)=>{this.resolveReady=e,this.rejectReady=t}),this.worker=new Worker(new URL(`/celox/playground/assets/celox-compiler-worker-DP-2Vh1J.js`,``+import.meta.url),{type:`module`}),this.worker.addEventListener(`message`,e=>{this.handleMessage(e.data)}),this.worker.addEventListener(`error`,e=>{this.fail(Error(e.message||`Celox compiler worker failed`))}),this.worker.addEventListener(`messageerror`,()=>{this.fail(Error(`Celox compiler worker sent an invalid message`))})}async genTsFromSource(e){return this.request({type:`genTsFromSource`,sources:e})}genTsFromSourceLatest(e){return new Promise((t,n)=>{let r={resolve:t,reject:n};this.analysisInFlight?this.queuedAnalysis?(this.queuedAnalysis.sources=e,this.queuedAnalysis.waiters.push(r)):this.queuedAnalysis={sources:e,waiters:[r]}:(this.analysisInFlight=!0,this.runAnalysis({sources:e,waiters:[r]}))})}async runTimedTestbench(e,t,n){return this.request({type:`runTimedTestbench`,sources:e,top:t,options:n})}async compile(e,t,n){return this.request({type:`compile`,sources:e,top:t,fourState:n.fourState})}async request(e){if(this.terminalError||(await this.ready,this.terminalError))throw this.terminalError;let t=this.nextRequestId++,n=new Promise((e,n)=>{this.pending.set(t,{resolve:e,reject:n})});return this.worker.postMessage({...e,id:t}),n}async runAnalysis(e){try{let t=await this.genTsFromSource(e.sources);for(let n of e.waiters)n.resolve(t)}catch(t){let n=t instanceof Error?t:Error(String(t));for(let t of e.waiters)t.reject(n)}finally{let e=this.queuedAnalysis;this.queuedAnalysis=void 0,e?this.runAnalysis(e):this.analysisInFlight=!1}}handleMessage(e){if(e.type===`ready`){this.resolveReady();return}if(e.type===`initError`){this.fail(Error(e.error));return}let t=this.pending.get(e.id);t&&(this.pending.delete(e.id),e.type===`result`?t.resolve(e.value):t.reject(Error(e.error)))}fail(e){if(!this.terminalError){this.terminalError=e,this.rejectReady(e);for(let t of this.pending.values())t.reject(e);this.pending.clear()}}};function l0(e){return/\.svh?$/i.test(e)}function u0(e){return e.endsWith(`.veryl`)}function d0(e){return l0(e)||u0(e)}function f0(e){let t=[],n=/(?:^|\s)(?:module|macromodule)\s+([A-Za-z_][\w]*)/gm,r=m0(e),i;for(;(i=n.exec(r))!==null;)t.push(i[1]);return t}function p0(e,t,n){let r=new Set,i=e=>{let t=e.replace(/\\/g,`/`).replace(/^\.\//,``);r.add(t);let n=t.lastIndexOf(`.`);if(n>0){let e=t.slice(n+1);r.add(`${t.slice(0,n)}.d.${e}.ts`)}};n&&i(n);for(let n of t)f0(n.content).includes(e)&&i(n.path);for(let t of[`veryl`,`sv`,`svh`])i(`src/${e}.${t}`);return[...r]}function m0(e){return e.replace(/\/\*[\s\S]*?\*\//g,` `).replace(/\/\/[^\n]*/g,` `)}function h0(e){let t=[],n=0,r=0;for(let i=0;i<e.length;i++){let a=e[i];a===`(`||a===`[`||a===`{`?n++:a===`)`||a===`]`||a===`}`?n--:a===`,`&&n===0&&(t.push(e.slice(r,i)),r=i+1)}return t.push(e.slice(r)),t.map(e=>e.trim()).filter(Boolean)}function g0(e,t){let n=0;for(let r=t;r<e.length;r++)if(e[r]===`(`)n++;else if(e[r]===`)`&&--n===0)return{text:e.slice(t+1,r),end:r};return null}function _0(e){if(!e)return 1;let t=e.match(/^\[\s*(-?\d+)\s*:\s*(-?\d+)\s*\]$/);return t?Math.abs(Number(t[1])-Number(t[2]))+1:1}function v0(e){return e===`string`?`string`:e===`bit`||e===`int`?`bit`:`logic`}function y0(e,t){let n=e.trim();if(!n)return null;let r=n.indexOf(`=`);r>=0&&(n=n.slice(0,r).trim());let i=t?{...t}:{direction:`input`,kind:`logic`,width:1},a=n.match(/^(input|output|inout|ref)\b\s*/);a&&(i.direction=a[1],n=n.slice(a[0].length)),n=n.replace(/^(?:wire|tri|uwire|var)\b\s*/,``);let o=n.match(/^(logic|reg|bit|integer|int|time|string)\b\s*(?:signed|unsigned)?\s*/);o?(i.kind=v0(o[1]),n=n.slice(o[0].length)):n=n.replace(/^(?:signed|unsigned)\b\s*/,``);let s=n.match(/^(\[[^\]]*\](?:\s*\[[^\]]*\])?)\s*/);s&&(i.width=_0(s[1].trim().split(/\s+/)[0]),n=n.slice(s[0].length));let c=n.match(/^([A-Za-z_][\w]*)/);return c?{name:c[1],shape:i,isArray:/^\s*\[/.test(n.slice(c[0].length))}:null}function b0(e,t){let n=e.kind===`logic`;return{direction:e.direction===`ref`?`inout`:e.direction,kind:e.kind,width:e.width,...t?{isArray:t}:{},is4state:n}}function x0(e){let t={},n=m0(e),r=n.match(/(?:module|macromodule)\s+[A-Za-z_][\w]*/);if(!r||r.index===void 0)return t;let i=r.index+r[0].length,a=n.slice(i).match(/^\s*#\s*\(/);if(a){let e=g0(n,i+a[0].length-1);e&&(i=e.end+1)}let o=n.indexOf(`(`,i);if(o<0)return t;let s=g0(n,o);if(!s)return t;let c=null;for(let e of h0(s.text)){let n=y0(e,c);n&&(c=n.shape,t[n.name]=b0(n.shape,n.isArray))}let l=n.slice(s.end+1),u=/\b(input|output|inout)\s+(?:(?:wire|tri|var)\s+)?(logic|reg|bit|integer|int|time|string)?\s*(?:signed|unsigned)?\s*(\[[^\]]*\])?\s*([^;]+);/g,d;for(;(d=u.exec(l))!==null;)for(let e of h0(d[4])){let n=e.match(/^([A-Za-z_][\w]*)/)?.[1];if(!n)continue;let r=v0(d[2]);t[n]=b0({direction:d[1],kind:r,width:_0(d[3])},/^\s*\[/.test(e.slice(n.length)))}return t}function S0(e,t){let n=e;for(let e of t){let t=n[e];if(t!==void 0)return t}throw Error(`Missing Monaco enum value for ${t.join(` / `)}`)}var C0=[`lib.es2022.d.ts`,`lib.es2020.bigint.d.ts`,`lib.dom.d.ts`,`lib.dom.iterable.d.ts`],w0=`file:///node_modules/@celox-sim/celox`;function T0(e){return e.replace(/from\s+["']\.\/([\w-]+)\.js["']/g,`from "@celox-sim/celox/$1"`)}function E0(e){let t=[];for(let[n,r]of Object.entries(e)){let e=/([\w-]+)\.d\.ts$/.exec(n)?.[1];if(!e)continue;let i=T0(r);t.push({content:i,filePath:`${w0}/dist/${e}.d.ts`}),t.push({content:i,filePath:`${w0}/${e}.d.ts`})}return t}var ev=Symbol.for(`veryl:X`),tv=Symbol.for(`veryl:Z`);function nv(e,t){return{__fourState:!0,value:BigInt(e),mask:BigInt(t)}}var rv=0xffffffff;function iv(e,t){if(!Number.isInteger(e)||e<0||e>rv)throw RangeError(`${t} ${e} must be an integer between 0 and ${rv}`)}function av(e,t){if(iv(e,`Event ID`),!t.has(e)){let n=[...t].sort((e,t)=>e-t).join(`, `);throw RangeError(`Unknown event ID ${e}. Available IDs: ${n||`(none)`}`)}}function ov(e,t,n){let r,i,a=!1;if(typeof t==`object`&&t?(r=t.id,i=n??1,a=!0):typeof t==`number`&&n!==void 0?(r=t,i=n,a=!0):(r=e.defaultEventId,i=typeof t==`number`?t:n??1),iv(i,`Tick count`),a)av(r,e.knownEventIds);else if(i>0){if(e.knownEventIds.size===0)throw Error(`Simulator has no events to tick`);av(r,e.knownEventIds)}e.flushDirty();for(let t=0;t<i;t++)e.tickOne(r)}function sv(e,t){let n=new Uint8Array(e.buffer);for(let[e,r]of t)n.fill(255,e,e+r*2)}function cv(e,t,n,r){let i=n===ev,a=n===tv,o=typeof n==`object`&&!!n&&n.__fourState===!0;if((i||a||o)&&(!r||!t.is_4state))throw Error(`Cannot assign a 4-state value in 2-state mode`);let s=(1n<<BigInt(t.width))-1n,c,l;i?l=c=s:a?(c=0n,l=s):o?(c=n.value&s,l=n.mask&s):(c=BigInt(n)&s,l=0n);for(let n=0;n<t.byte_size;n++)e.setUint8(t.offset+n,Number(c&255n)),c>>=8n;if(t.is_4state)for(let n=0;n<t.byte_size;n++)e.setUint8(t.offset+t.byte_size+n,Number(l&255n)),l>>=8n}function lv(e){return typeof e==`object`&&!!e&&e.__fourState===!0}function uv(e,t,n){if(n<=8){let r=e.getUint8(t);return n===8?r:r&(1<<n)-1}if(n<=16){let r=e.getUint16(t,!0);return n===16?r:r&(1<<n)-1}if(n<=24){let r=e.getUint16(t,!0)|e.getUint8(t+2)<<16;return n===24?r:(r&(1<<n)-1)>>>0}if(n<=32){let r=e.getUint32(t,!0);return n===32?r:(r&(1<<n)-1)>>>0}let r=e.getUint32(t,!0),i;return i=n<=40?e.getUint8(t+4):n<=48?e.getUint16(t+4,!0):e.getUint16(t+4,!0)|e.getUint8(t+6)<<16,r+(i&(1<<n-32)-1)*4294967296}function dv(e,t,n,r){if(n<=8)e.setUint8(t,r&(1<<n)-1);else if(n<=16)e.setUint16(t,r&(1<<n)-1,!0);else if(n<=24){let i=(r&(1<<n)-1)>>>0;e.setUint16(t,i&65535,!0),e.setUint8(t+2,i>>>16&255)}else if(n<=32)e.setUint32(t,r>>>0,!0);else{let i=Math.floor(r/4294967296)&(1<<n-32)-1;e.setUint32(t,r>>>0,!0),n<=40?e.setUint8(t+4,i&255):n<=48?e.setUint16(t+4,i&65535,!0):(e.setUint16(t+4,i&65535,!0),e.setUint8(t+6,i>>>16&255))}}function fv(e,t,n){let r=0n,i=Math.floor(n/8);for(let n=0;n<i;n++){let i=e.getBigUint64(t+n*8,!0);r|=i<<BigInt(n*64)}let a=n%8;if(a>0){let n=t+i*8;for(let t=0;t<a;t++)r|=BigInt(e.getUint8(n+t))<<BigInt(i*64+t*8)}return r}function pv(e,t,n,r){let i=Math.floor(n/8);for(let n=0;n<i;n++)e.setBigUint64(t+n*8,r&18446744073709551615n,!0),r>>=64n;let a=n%8;if(a>0){let n=t+i*8;for(let t=0;t<a;t++)e.setUint8(n+t,Number(r&255n)),r>>=8n}}function mv(e,t,n){let r=BigInt.asUintN(t.width,typeof n==`bigint`?n:BigInt(n));t.width<=53?dv(e,t.offset,t.width,Number(r)):pv(e,t.offset,t.byteSize,r)}function hv(e,t,n,r,i,a){let o=new DataView(e),s=Object.create(null);for(let[e,a]of Object.entries(n)){if(a.type===`clock`)continue;if(a.interface){let n=bv(o,t,a.interface,e,r,i);Object.defineProperty(s,e,{value:n,enumerable:!0,configurable:!1,writable:!1});continue}let n=t[e];if(n){if(a.arrayDims&&a.arrayDims.length>0){let t=Ev(o,n,a,r,i);Object.defineProperty(s,e,{value:t,enumerable:!0,configurable:!1,writable:!1})}else yv(s,e,o,n,a,r,i)}}if(a){for(let[t,n]of Object.entries(a.children))if(n.length===1&&!n[0].indexed&&(n[0].index??0)===0){let a=gv(e,n[0],r,i);Object.defineProperty(s,t,{value:a,enumerable:!0,configurable:!1,writable:!1})}else if(n.length>0){let a=[];n.forEach((t,n)=>{a[t.index??n]=gv(e,t,r,i)}),Object.defineProperty(s,t,{value:a,enumerable:!0,configurable:!1,writable:!1})}}return s}function gv(e,t,n,r){let i=new DataView(e),a=Object.create(null);for(let[e,o]of Object.entries(t.ports)){if(o.type===`clock`)continue;if(o.interface){let s=bv(i,t.forDut,o.interface,e,n,r);Object.defineProperty(a,e,{value:s,enumerable:!0,configurable:!1,writable:!1});continue}let s=t.forDut[e];if(s){if(o.arrayDims&&o.arrayDims.length>0){let t=Ev(i,s,o,n,r);Object.defineProperty(a,e,{value:t,enumerable:!0,configurable:!1,writable:!1})}else yv(a,e,i,s,o,n,r)}}for(let[i,o]of Object.entries(t.children))if(o.length===1&&!o[0].indexed&&(o[0].index??0)===0){let t=gv(e,o[0],n,r);Object.defineProperty(a,i,{value:t,enumerable:!0,configurable:!1,writable:!1})}else if(o.length>0){let t=[];o.forEach((i,a)=>{t[i.index??a]=gv(e,i,n,r)}),Object.defineProperty(a,i,{value:t,enumerable:!0,configurable:!1,writable:!1})}return a}function _v(e,t){if(!e.decodeString)throw Error(`String signals require string support in the addon`);return e.decodeString(Number(t))}function vv(e,t){if(typeof t!=`string`)throw TypeError(`Expected a SystemVerilog string value`);if(!e.encodeString)throw Error(`String signals require string support in the addon`);return BigInt(e.encodeString(t))}function yv(e,t,n,r,i,a,o){let s=i?.direction===`output`,c=i?.direction===`input`,l=()=>{if(o.disposed)throw Error(`Simulator has been disposed`);return o.dirty&&!c&&(a.evalComb(),o.dirty=!1),function(e,t){return t.width<=53?BigInt(uv(e,t.offset,t.width)):BigInt.asUintN(t.width,fv(e,t.offset,t.byteSize))}(n,r)},u=()=>{if(o.disposed)throw Error(`Simulator has been disposed`);if(s)throw Error(`Cannot write to output port '${t}'`)};r.typeKind===`string`?Object.defineProperty(e,t,{get:()=>_v(a,l()),set(e){u(),mv(n,r,vv(a,e)),o.dirty=!0,o.written=!0},enumerable:!0}):Object.defineProperty(e,t,{get:l,set(e){if(u(),e===Symbol.for(`veryl:X`)){if(!r.is4state)throw Error(`Port '${t}' is not 4-state; cannot assign X`);(function(e,t){let n=(1n<<BigInt(t.width))-1n;mv(e,t,n),mv(e,{offset:t.offset+t.byteSize,width:t.width,byteSize:t.byteSize,is4state:!1,direction:t.direction},n)})(n,r)}else if(e===Symbol.for(`veryl:Z`)){if(!r.is4state)throw Error(`Port '${t}' is not 4-state; cannot assign Z`);(function(e,t){mv(e,t,0n);let n=(1n<<BigInt(t.width))-1n;mv(e,{offset:t.offset+t.byteSize,width:t.width,byteSize:t.byteSize,is4state:!1,direction:t.direction},n)})(n,r)}else if(lv(e)){if(!r.is4state)throw Error(`Port '${t}' is not 4-state; cannot assign FourState`);(function(e,t,n){mv(e,t,n.value),mv(e,{offset:t.offset+t.byteSize,width:t.width,byteSize:t.byteSize,is4state:!1,direction:t.direction},n.mask)})(n,r,e)}else mv(n,r,typeof e==`bigint`?e:BigInt(e)),r.is4state&&mv(n,{offset:r.offset+r.byteSize,width:r.width,byteSize:r.byteSize,is4state:!1,direction:r.direction},0n);o.dirty=!0,o.written=!0},enumerable:!0,configurable:!1})}function bv(e,t,n,r,i,a){let o=Object.create(null);for(let[s,c]of Object.entries(n)){let n=`${r}.${s}`,l=t[n];if(l){if(c.interface){let r=bv(e,t,c.interface,n,i,a);Object.defineProperty(o,s,{value:r,enumerable:!0,configurable:!1,writable:!1})}else if(c.arrayDims&&c.arrayDims.length>0){let t=Ev(e,l,c,i,a);Object.defineProperty(o,s,{value:t,enumerable:!0,configurable:!1,writable:!1})}else yv(o,s,e,l,c,i,a)}}return o}function xv(e,t,n,r,i){let a=r*n,o=t+(a>>3),s=a&7,c=(1<<n)-1,l=i&c,u=e.getUint8(o);if(e.setUint8(o,u&~(c<<s&255)|l<<s&255),s+n>8){let t=8-s,n=e.getUint8(o+1),r=c>>t;e.setUint8(o+1,n&~r|l>>t)}}function Sv(e,t,n,r){let i=r*n,a=t+(i>>3),o=i&7,s=o+n+7>>3,c=0n;for(let t=0;t<s;t++)c|=BigInt(e.getUint8(a+t))<<BigInt(t*8);return(c>>=BigInt(o))&(1n<<BigInt(n))-1n}function Cv(e,t,n,r,i){let a=r*n,o=t+(a>>3),s=a&7,c=s+n+7>>3,l=0n;for(let t=0;t<c;t++)l|=BigInt(e.getUint8(o+t))<<BigInt(t*8);let u=(1n<<BigInt(n))-1n,d=u<<BigInt(s);l=l&~d|(i&u)<<BigInt(s);for(let t=0;t<c;t++)e.setUint8(o+t,Number(l>>BigInt(t*8)&255n))}function wv(e,t,n,r){let i=t.offset,a=(1n<<BigInt(n))-1n;if(t.arrayElementStride!==void 0&&t.arrayPlaneSize!==void 0){let r=t.arrayElementStride,o=Math.ceil(n/8),s=t.arrayPlaneSize,c=(e,t)=>i+(t?s:0)+e*r;return{read(t,n){return fv(e,c(t,n),o)&a},write(t,n,r){pv(e,c(t,n),o,r&a)}}}let o=Math.ceil(r*n/8),s=e=>i+(e?o:0);if(n<8)return{read(t,r){return BigInt(function(e,t,n,r){let i=r*n,a=t+(i>>3),o=i&7,s=(1<<n)-1;return o+n<=8?e.getUint8(a)>>o&s:(e.getUint8(a)|e.getUint8(a+1)<<8)>>o&s}(e,s(r),n,t))},write(t,r,i){xv(e,s(r),n,t,Number(i&a))}};if(n%8!=0)return{read(t,r){return Sv(e,s(r),n,t)},write(t,r,i){Cv(e,s(r),n,t,i)}};let c=n/8,l=n===8||n===16||n===32,u=(e,t)=>s(t)+e*c;return{read(t,r){let i=u(t,r);return l?BigInt(uv(e,i,n)):fv(e,i,c)&a},write(t,r,i){let o=u(t,r),s=i&a;l?dv(e,o,n,Number(s)):pv(e,o,c,s)}}}function Tv(e,t){if(!Number.isInteger(e)||e<0||e>=t)throw RangeError(`Array index ${e} is out of bounds for length ${t}`)}function Ev(e,t,n,r,i){let a=n.arrayDims,o=n.width,s=a.reduce((e,t)=>e*t,1),c=n.direction===`output`,l=n.direction===`input`,u=t.is4state,d=(1n<<BigInt(o))-1n,f=wv(e,t,o,s),p=e=>{if(i.disposed)throw Error(`Simulator has been disposed`);return Tv(e,s),i.dirty&&!l&&(r.evalComb(),i.dirty=!1),f.read(e,!1)},m=e=>{if(i.disposed)throw Error(`Simulator has been disposed`);if(Tv(e,s),c)throw Error(`Cannot write to output array port`)};return t.typeKind===`string`?{length:s,at:e=>_v(r,p(e)),set(e,t){m(e),f.write(e,!1,vv(r,t)),i.dirty=!0,i.written=!0}}:{length:s,at:p,set(e,t){if(m(e),t===Symbol.for(`veryl:X`)){if(!u)throw Error(`Array port is not 4-state; cannot assign X`);f.write(e,!1,d),f.write(e,!0,d)}else if(t===Symbol.for(`veryl:Z`)){if(!u)throw Error(`Array port is not 4-state; cannot assign Z`);f.write(e,!1,0n),f.write(e,!0,d)}else if(lv(t)){if(!u)throw Error(`Array port is not 4-state; cannot assign FourState`);f.write(e,!1,t.value),f.write(e,!0,t.mask)}else{let n=typeof t==`bigint`?t:BigInt(t);f.write(e,!1,n),u&&f.write(e,!0,0n)}i.dirty=!0,i.written=!0}}}function ey(e,t){let n=new Map;return r=>{if(n.has(r))return n.get(r);let i=e(r),a;if(i){let e=t(r,`evalOnly`),n=t(r,`apply`);a=e&&n?{evalApply:i,evalOnly:e,apply:n}:{evalApply:i}}return n.set(r,a),a}}var ty=2;function ny(e,t,n){let r=(t&n&ty)!==0;switch(e){case`posedge`:return t!==1&&n!==0&&!r;case`negedge`:return t!==0&&n!==1&&!r;default:return t!==n}}var ry=class{memory;plans;eventNames;kernels;evalComb;constructor(e,t,n,r,i){this.memory=e,this.plans=t,this.eventNames=new Map(Object.entries(n).map(([e,t])=>[t,e])),this.kernels=r,this.evalComb=i}hasDerived(e){let t=this.plan(e);return!!t&&(t.domains.length>0||t.gated.length>0)}activeEdgeIsRising(e){return this.plan(e)?.edge!==`negedge`}tick(e){let t=this.name(e),n=this.plan(e);if(!n){this.evalComb(),this.kernels(t)?.evalApply(),this.evalComb();return}let r=n.edge!==`negedge`,i=this.edges([e],[r]);(i=this.edges([e],[!r],!i))||this.evalComb()}edges(e,t,n=!0){let r=[],i=[],a=[],o=[],s=!1,c=!1;if(e.forEach((e,n)=>{let l=this.name(e),u=this.plan(e);if(!u)return;let d=+!!t[n],f=this.level(u.signal);if(f===d||i.some(e=>e.signal.offset===u.signal.offset))return;s=!0,c||=u.combRead,this.setLevel(u.signal,d);let p={signal:u.signal,from:f,to:d};if((u.edge===`any`||u.edge===`posedge`==(d===1))&&r.push(l),u.gated.length>0){i.push(p);for(let e of u.gated)o.some(([t])=>t.event===e.event)||o.push([e,i.length-1])}for(let e of u.domains)a.some(t=>t.event===e.event)||a.push(e)}),!s)return!n;let l=e=>!r.includes(e.event);return this.run(r,a.filter(l),o.filter(([e])=>l(e)),i,{settle:n||c,persist:!0})||!n&&!c}run(e,t,n,r,i){let a=t.map(e=>({domain:e,was:this.level(e.signal),fired:!1}));if(n.length===0)return e.length!==0&&(this.fire(e,i.settle),this.evalComb(),this.rounds(a),!0);let o=i.persist?[]:r.map(e=>this.saveLevel(e.signal)),s=!1;for(let e of r)this.level(e.signal)!==e.from&&(this.setLevel(e.signal,e.from),s=!0);(s||i.settle)&&this.evalComb();let c=n.map(([e])=>this.level(e.signal));for(let e of r)this.setLevel(e.signal,e.to);this.evalComb();let l=n.map(([e],t)=>{let n=this.level(e.signal);return{domain:e,was:n,fired:ny(e.edge,c[t]??n,n)}});return this.fire([...e,...l.filter(e=>e.fired).map(e=>e.domain.event)],!1),this.evalComb(),this.rounds([...a,...l]),i.persist||(r.forEach((e,t)=>{this.restoreLevel(e.signal,o[t]??[0,0])}),this.evalComb()),!0}rounds(e){for(;;){let t=e.filter(e=>!e.fired&&ny(e.domain.edge,e.was,this.level(e.domain.signal)));if(t.length===0)return;this.fire(t.map(e=>e.domain.event),!1);for(let e of t)e.fired=!0;this.evalComb()}}fire(e,t){t&&this.evalComb();let n=e.map(e=>this.kernels(e)).filter(e=>e!==void 0),[r]=n;if(n.length===1&&r!==void 0)r.evalApply();else{for(let e of n)e.evalOnly?e.evalOnly():e.evalApply();for(let e of n)e.apply?.()}}bytes(){return new Uint8Array(this.memory.buffer)}byte(e){return this.bytes()[e]??0}fourState(e){return e.fourState??this.plans.fourState}level(e){let t=this.byte(e.offset)&1;return this.fourState(e)&&this.byte(e.offset+1)&1?ty|t:t}setLevel(e,t){let n=this.bytes();if(n[e.offset]=this.byte(e.offset)&-2|t&1,this.fourState(e)){let r=(t&ty)===0?0:1;n[e.offset+1]=this.byte(e.offset+1)&-2|r}}saveLevel(e){return[this.byte(e.offset),this.fourState(e)?this.byte(e.offset+1):0]}restoreLevel(e,t){let n=this.bytes();n[e.offset]=t[0],this.fourState(e)&&(n[e.offset+1]=t[1])}name(e){let t=this.eventNames.get(e);if(t===void 0)throw RangeError(`Unknown event ID ${e}`);return t}plan(e){return this.plans.events[this.name(e)]}};t(((e,t)=>{t.exports={}}))();function iy(e){let t=JSON.parse(e),n={},r={};for(let[e,i]of Object.entries(t)){let t={offset:i.offset,width:i.width,byteSize:i.byte_size>0?i.byte_size:Math.ceil(i.width/8),is4state:i.is_4state,direction:i.direction,arrayElementStride:i.array_element_stride,arrayPlaneSize:i.array_plane_size},a={...t,typeKind:i.type_kind};i.array_dims&&i.array_dims.length>0&&(a.arrayDims=i.array_dims),i.associated_clock&&(a.associatedClock=i.associated_clock),n[e]=a,r[e]=i.type_kind===`string`?a:t}return{signals:n,forDut:r}}function ay(e,t){let n=Object.create(null);for(let[t,r]of Object.entries(e)){let e=r.typeKind,i;i=e===`clock`?`clock`:e.startsWith(`reset`)?`reset`:e===`bit`||e===`string`?e:`logic`;let a={direction:r.direction,type:i,width:r.width,is4state:r.is4state};r.arrayDims&&r.arrayDims.length>0&&(a.arrayDims=r.arrayDims),n[t]=a}let r=Object.create(null),i=new Map;for(let[e,t]of Object.entries(n)){let n=e.indexOf(`.`);if(n<0){r[e]=t;continue}let a=e.slice(0,n),o=e.slice(n+1);if(!i.has(a)){let e=Object.create(null);i.set(a,e),r[a]={direction:`inout`,type:`logic`,width:0,interface:e}}i.get(a)[o]=t}return r}function oy(e,t,n){if(n!==4n&&n!==5n&&n!==260n&&n!==261n)throw Error(`Unsupported WebAssembly floating-point helper: ${n}`);let r=(n&256n)!=0n,i=new DataView(new ArrayBuffer(8)),a=e=>(i.setBigUint64(0,BigInt.asUintN(64,e),!0),r?i.getFloat64(0,!0):i.getFloat32(0,!0)),o=a(e),s=a(t),c=(n&255n)==4n?o%s:o===1||Math.abs(o)===1&&!Number.isFinite(s)&&!Number.isNaN(s)?1:o**s;return r?(i.setFloat64(0,c,!0),i.getBigInt64(0,!0)):(i.setFloat32(0,c,!0),BigInt(i.getUint32(0,!0)))}function sy(e){return()=>e.exports.run()}function cy(){throw Error(`memory files ($readmemh, $readmemb) are not supported in the Playground`)}var ly=class{heap;layout;events;eventNames;knownEventIds;view;runner;fourState;dirty=!1;comb;constructor(e,t){this.heap=t,this.layout=e.layout,this.events=e.events,this.eventNames=Object.keys(e.events),this.knownEventIds=new Set(Object.values(e.events)),this.fourState=e.fourState;let n=Math.max(1,Math.ceil(e.totalSize/65536)),r=new WebAssembly.Memory({initial:n});sv(r,e.fourStateInitRegions),this.view=new DataView(r.buffer);let i=e=>sy(new WebAssembly.Instance(e,{env:{memory:r,celox_extern_4294967295:oy,celox_extern_4294967294:t?.heapCall.bind(t)??cy}}));this.comb=i(e.combModule);let a=new Map;for(let[t,n]of Object.entries(e.eventModules))a.set(t,i(n));let o=ey(e=>a.get(e),(t,n)=>{let r=e.phaseModules[t];return r?i(r[n]):void 0});this.runner=new ry(r,e.edgePlans,e.events,o,this.comb)}evalComb(){this.comb(),this.dirty=!1}flushDirty(){this.dirty&&this.evalComb()}tickOne(e){this.runner.tick(e),this.dirty=!1}edges(e,t){this.dirty=!this.runner.edges(e,t,this.dirty)}activeIsRising(e){return this.runner.activeEdgeIsRising(e)}resolveEvent(e){let t=this.events[e];if(t===void 0)throw Error(`Unknown event '${e}'. Available: ${this.eventNames.join(`, `)}`);return t}signal(e){let t=this.layout[e];if(!t)throw Error(`Unknown port '${e}'. Available: ${Object.keys(this.layout).join(`, `)}`);return t}read(e,t=0){let n=0n,r=e.offset+t*e.byte_size;for(let t=e.byte_size-1;t>=0;t--)n=n<<8n|BigInt(this.view.getUint8(r+t));return e.width<64&&(n&=(1n<<BigInt(e.width))-1n),n}write(e,t){let n=this.layout[e];if(!n)throw Error(`Signal '${e}' not found`);cv(this.view,n,t,this.fourState),this.dirty=!0}dut(){let{signals:e,forDut:t}=iy(JSON.stringify(this.layout)),n=Object.fromEntries(Object.entries(e).filter(([,e])=>e.typeKind===`string`||e.arrayDims?.length)),r=this.heap,i=hv(this.view.buffer,t,ay(n,this.events),{evalComb:()=>this.evalComb(),encodeString:r?.encodeString.bind(r),decodeString:r?.decodeString.bind(r)},this);return new Proxy(i,{get:(e,t)=>{if(Object.hasOwn(e,t))return e[t];let n=this.layout[t];if(n)return n.direction!==`input`&&this.flushDirty(),this.read(n)},set:(e,t,n)=>Object.hasOwn(e,t)?Reflect.set(e,t,n):(this.write(t,n),!0)})}disposed=!1;dispose(){this.disposed=!0,this.heap?.dispose()}fourStateOf(e){let t=this.signal(e);return t.direction!==`input`&&this.flushDirty(),{__fourState:!0,value:this.read(t),mask:t.is_4state?this.read(t,1):0n}}dump(e,t){this.flushDirty();let n=Object.entries(this.layout);t?.(e,n.map(([e,t])=>({name:e,width:t.width})),n.map(([,e])=>this.read(e)))}};function uy(e,t,n){let r=new ly(e,n),i=r.eventNames.length>0?r.events[r.eventNames[0]]:-1,a={defaultEventId:i,knownEventIds:r.knownEventIds,flushDirty:()=>r.flushDirty(),tickOne:e=>r.tickOne(e)},o=e=>{if(e===void 0){if(r.knownEventIds.size===0)throw Error(`Simulator has no events`);return i}let t=typeof e==`number`?e:e.id;if(!r.knownEventIds.has(t))throw RangeError(`Unknown event ID ${t}`);return t},s={dut:r.dut(),warnings:[],tick(e,t){ov(a,e,t)},edges(e){let t=[],n=[];for(let[r,i]of e){if(i!==`posedge`&&i!==`negedge`)throw RangeError(`Unknown clock edge '${String(i)}'`);t.push(o(r)),n.push(i===`posedge`)}r.edges(t,n)},posedge(e){s.edges([[o(e),`posedge`]])},negedge(e){s.edges([[o(e),`negedge`]])},activeEdge(e){let t=o(e);s.edges([[t,r.activeIsRising(t)?`posedge`:`negedge`]])},inactiveEdge(e){let t=o(e);s.edges([[t,r.activeIsRising(t)?`negedge`:`posedge`]])},event(e){return{name:e,id:r.resolveEvent(e)}},fourState(e){return r.fourStateOf(e)},dump(e){r.dump(e,t)},dispose:()=>r.dispose()};return s}function dy(e,t,n){let r=new ly(e,n),{layout:i}=r,a=[],o=new Map,s=0;function c(e){let t=0,n=a.length;for(;t<n;){let r=t+n>>>1;a[r].time<=e.time?t=r+1:n=r}a.splice(t,0,e)}function l(){let e=a[0];if(!e)return null;let t=e.time,n=[];for(;a.length>0&&a[0].time===t;)n.push(a.shift());s=t,r.edges(n.map(e=>e.eventId),n.map(e=>e.nextVal!==0)),r.flushDirty();for(let e of n)e.clockHalfPeriod!=null&&c({time:s+e.clockHalfPeriod,eventId:e.eventId,nextVal:1-e.nextVal,clockHalfPeriod:e.clockHalfPeriod});return s}let u=r.dut(),d={dut:u,warnings:[],addClock(e,t){let n=r.resolveEvent(e);o.set(e,{period:t.period,eventId:n}),c({time:s+(t.initialDelay??0),eventId:n,nextVal:1,clockHalfPeriod:t.period/2})},schedule(e,t){c({time:t.time,eventId:r.resolveEvent(e),nextVal:t.value})},step:l,time(){return s},nextEventTime(){return a[0]?.time??null},runUntil(e,t){let n=t?.maxSteps,r=0;for(;a.length>0&&a[0].time<=e;)if(l(),r++,n!=null&&r>=n)throw Error(`runUntil: exceeded ${n} steps at time ${s} (target ${e})`);s=e},waitUntil(e,t){let n=t?.maxSteps??1e5,r=0;for(;!e()&&a.length!==0;)if(l(),++r>=n)throw Error(`waitUntil: condition not met after ${n} steps at time ${s}`);return s},waitForCycles(e,t,n){if(!o.has(e))throw Error(`No clock registered for '${e}'. Call addClock() first.`);let a=i[e];if(!a)throw Error(`No layout entry for clock '${e}'.`);let s=()=>r.view.getUint8(a.offset)&1,c=s(),l=t;return d.waitUntil(()=>{let e=s();return c===0&&e!==0&&l--,c=e,l<=0},n)},reset(e,t){let n=r.signal(e).type_kind??``;if(!n.startsWith(`reset`))throw Error(`Port '${e}' is not a reset signal (type_kind: '${n}').`);let i=n===`reset_async_low`||n===`reset_sync_low`,a=i?0n:1n,c=i?1n:0n;if(t?.duration!=null)u[e]=a,d.runUntil(s+t.duration);else{let n=o.keys().next().value;if(n)u[e]=a,d.waitForCycles(n,t?.activeCycles??2);else{let t=r.events[e];t===void 0?u[e]=a:(u[e]=c,r.edges([t],[a===1n]),r.flushDirty())}}u[e]=c},event(e){return{name:e,id:r.resolveEvent(e)}},fourState(e){return r.fourStateOf(e)},dump(e){r.dump(e,t)},dispose:()=>r.dispose()};return d}var fy=`#share=`,py=131072,my=524288,hy=64;function gy(e){return!e||e.length>256||e.startsWith(`/`)||e.startsWith(`\\`)||e.includes(`\0`)||e.includes(`\\`)?!1:e.split(`/`).every(e=>e.length>0&&e!==`.`&&e!==`..`)}function _y(e){let t=``,n=32768;for(let r=0;r<e.length;r+=n){let i=e.subarray(r,r+n);t+=String.fromCharCode(...i)}return btoa(t).replace(/\+/g,`-`).replace(/\//g,`_`).replace(/=+$/,``)}function vy(e){if(!/^[A-Za-z0-9_-]*$/.test(e))return null;let t=e.replace(/-/g,`+`).replace(/_/g,`/`)+`=`.repeat((4-e.length%4)%4);try{let e=atob(t),n=new Uint8Array(e.length);for(let t=0;t<e.length;t++)n[t]=e.charCodeAt(t);return n}catch{return null}}async function yy(e){if(typeof CompressionStream!=`function`)return null;try{let t=new CompressionStream(`deflate-raw`),n=t.writable.getWriter(),r=n.write(new Uint8Array(e.buffer,e.byteOffset,e.byteLength)).then(()=>n.close()),i=t.readable.getReader(),a=[],o=0;for(;;){let{done:e,value:t}=await i.read();if(e)break;a.push(t),o+=t.byteLength}await r;let s=new Uint8Array(o),c=0;for(let e of a)s.set(e,c),c+=e.byteLength;return s}catch{return null}}async function by(e,t){if(typeof DecompressionStream!=`function`)return null;try{let n=new DecompressionStream(`deflate-raw`),r=n.writable.getWriter(),i=r.write(new Uint8Array(e.buffer,e.byteOffset,e.byteLength)).then(()=>r.close()).catch(()=>{}),a=n.readable.getReader(),o=[],s=0;for(;;){let{done:e,value:n}=await a.read();if(e)break;if((s+=n.byteLength)>t)return await a.cancel(),null;o.push(n)}await i;let c=new Uint8Array(s),l=0;for(let e of o)c.set(e,l),l+=e.byteLength;return c}catch{return null}}function xy(e){if(!e||typeof e!=`object`||Array.isArray(e))return null;let t=e;if(t.v!==1||!t.files||typeof t.files!=`object`||Array.isArray(t.files))return null;let n=Object.entries(t.files);if(n.length===0||n.length>hy)return null;let r={};for(let[e,t]of n){if(!gy(e)||typeof t!=`string`)return null;r[e]=t}let i={v:1,files:r};return typeof t.active==`string`&&Object.hasOwn(r,t.active)&&(i.active=t.active),typeof t.target==`string`&&(i.target=t.target),typeof t.args==`string`&&(i.args=t.args),i}async function Sy(e){let t=xy(e);if(!t)throw Error(`Invalid playground state for sharing`);let n=new TextEncoder().encode(JSON.stringify(t));if(n.byteLength>my)throw Error(`Playground workspace is too large to encode in a URL`);let r=await yy(n),i=r!==null&&r.byteLength<n.byteLength,a=`${fy}${i?`z.`:`u.`}${_y(i?r:n)}`;if(a.length>py)throw Error(`Encoded playground URL exceeds maximum length`);return a}async function Cy(e){let t=e.startsWith(`#`)?e:`#${e}`;if(!t.startsWith(`#share=`)||t.length>py)return null;let n=t.slice(7),r=n.slice(0,2);if(r!==`z.`&&r!==`u.`)return null;let i=vy(n.slice(2)),a;if(!i)return null;if(r===`z.`)a=await by(i,my);else{if(i.byteLength>my)return null;a=i}if(!a)return null;try{let e=new TextDecoder(`utf-8`,{fatal:!0}).decode(a);return xy(JSON.parse(e))}catch{return null}}var wy=`module Counter (
    input  logic       clk,
    input  logic       rst_n,
    input  logic       en,
    output logic [7:0] count
);
    always_ff @(posedge clk or negedge rst_n) begin
        if (!rst_n) begin
            count <= 8'd0;
        end else if (en) begin
            count <= count + 8'd1;
        end
    end
endmodule
`,Ty={sv_adder:{sourcePath:`src/Adder.sv`,source:`module Adder (
    input  logic [15:0] a,
    input  logic [15:0] b,
    output logic [16:0] sum
);
    always_comb begin
        sum = a + b;
    end
endmodule
`,testbench:`import { describe, it, expect } from "vitest";
import { Simulator } from "@celox-sim/celox";
import { Adder } from "../src/Adder.sv";

describe("Adder (SystemVerilog)", () => {
    it("adds two small numbers", () => {
        const sim = Simulator.create(Adder);
        sim.dut.a = 100n;
        sim.dut.b = 200n;
        expect(sim.dut.sum).toBe(300n);
        sim.dispose();
    });

    it("handles overflow into the 17th bit", () => {
        const sim = Simulator.create(Adder);
        sim.dut.a = 0xFFFFn;
        sim.dut.b = 1n;
        expect(sim.dut.sum).toBe(0x10000n);
        sim.dispose();
    });
});
`},sv_counter:{sourcePath:`src/Counter.sv`,source:wy,testbench:`import { describe, it, expect } from "vitest";
import { Simulation } from "@celox-sim/celox";
import { Counter } from "../src/Counter.sv";

describe("Counter (SystemVerilog)", () => {
    it("resets and counts with time-based simulation", () => {
        const sim = Simulation.create(Counter);
        sim.addClock("clk", { period: 10 });

        // Assert and release the active-low async reset automatically
        sim.reset("rst_n");

        sim.dut.en = 1n;
        sim.waitForCycles("clk", 5);
        expect(sim.dut.count).toBe(5n);

        sim.dispose();
    });

    it("stays at zero when disabled", () => {
        const sim = Simulation.create(Counter);
        sim.addClock("clk", { period: 10 });
        sim.reset("rst_n");

        sim.dut.en = 0n;
        sim.waitForCycles("clk", 5);
        expect(sim.dut.count).toBe(0n);

        sim.dispose();
    });
});
`},sv_counter_vcd:{sourcePath:`src/Counter.sv`,source:wy,testbench:`import { describe, it, expect } from "vitest";
import { Simulation } from "@celox-sim/celox";
import { Counter } from "../src/Counter.sv";

describe("Counter (SystemVerilog Waveform)", () => {
    it("counts up with enable", () => {
        const sim = Simulation.create(Counter);
        sim.addClock("clk", { period: 10 });

        sim.dump(sim.time());
        sim.reset("rst_n");
        sim.dump(sim.time());

        sim.dut.en = 1n;
        sim.dump(sim.time());

        for (let i = 0; i < 100; i++) {
            const t = sim.step();
            if (t === null) break;
            sim.dump(t);
        }

        expect(sim.dut.count).toBeGreaterThan(0n);
        sim.dispose();
    });
});
`},sv_alu:{sourcePath:`src/Alu.sv`,source:`module Alu #(
    parameter int WIDTH = 8
) (
    input  logic [WIDTH-1:0] a,
    input  logic [WIDTH-1:0] b,
    input  logic [1:0]       op,
    output logic [WIDTH-1:0] y,
    output logic             zero
);
    always_comb begin
        case (op)
            2'b00:   y = a + b;
            2'b01:   y = a - b;
            2'b10:   y = a & b;
            default: y = a | b;
        endcase
    end

    assign zero = (y == '0);
endmodule
`,testbench:`import { describe, it, expect } from "vitest";
import { Simulator } from "@celox-sim/celox";
import { Alu } from "../src/Alu.sv";

describe("Alu (SystemVerilog)", () => {
    it("adds, subtracts, ands and ors by opcode", () => {
        const sim = Simulator.create(Alu);
        sim.dut.a = 0x3Cn;
        sim.dut.b = 0x0Fn;

        sim.dut.op = 0n;
        expect(sim.dut.y).toBe(0x4Bn);

        sim.dut.op = 1n;
        expect(sim.dut.y).toBe(0x2Dn);

        sim.dut.op = 2n;
        expect(sim.dut.y).toBe(0x0Cn);

        sim.dut.op = 3n;
        expect(sim.dut.y).toBe(0x3Fn);

        sim.dispose();
    });

    it("flags a zero result", () => {
        const sim = Simulator.create(Alu);
        sim.dut.a = 5n;
        sim.dut.b = 5n;
        sim.dut.op = 1n;

        expect(sim.dut.y).toBe(0n);
        expect(sim.dut.zero).toBe(1n);

        sim.dispose();
    });
});
`}};function Ey(e){return`sv:${e}`}function e2(e){if(!e.startsWith(`sv:`))return null;let t=e.slice(3).trim();return t.length>0?t:null}function t2(e){let t=new Set,n=[];for(let r of e)if(l0(r.path))for(let e of f0(r.content))t.has(e)||(t.add(e),n.push(e));return n}function n2(e){let t=!0,n,r=e.trim().split(/\s+/).filter(Boolean);for(let e=0;e<r.length;e++){let i=r[e];if(i===`--2state`||i===`--two-state`)t=!1;else if(i===`--4state`||i===`--four-state`)t=!0;else if(i===`--max-steps`&&e+1<r.length){let t=Number.parseInt(r[++e],10);Number.isFinite(t)&&t>0&&(n=t)}else if(i.startsWith(`--max-steps=`)){let e=Number.parseInt(i.slice(12),10);Number.isFinite(e)&&e>0&&(n=e)}}return n===void 0?{fourState:t}:{fourState:t,maxSteps:n}}var r2={sv_tb_veryl:{top:`Tb`,files:[{path:`src/Counter.veryl`,content:`module Counter (
    clk:   input  clock,
    rst:   input  reset,
    en:    input  logic,
    count: output logic<8>,
) {
    always_ff {
        if_reset {
            count = 0;
        } else if en {
            count += 1;
        }
    }
}
`},{path:`src/Tb.sv`,content:`// SystemVerilog testbench for the Veryl Counter.
// The Veryl module is instantiated by its emitted name, prj_Counter.
// The testbench generates the clock, drives reset/enable, and checks
// the counts itself; it reports through $display and the errors/done signals.
module Tb;
    timeunit 1ns;
    timeprecision 1ns;

    logic clk;
    logic rst;
    logic en;
    logic [7:0] count;
    int errors;
    bit done;

    prj_Counter dut (.clk(clk), .rst(rst), .en(en), .count(count));

    always #5 clk = ~clk;

    initial begin
        clk = 0;
        rst = 0;
        en = 0;
        errors = 0;
        done = 0;

        #12 rst = 1;
        en = 1;
        repeat (5) @(posedge clk);
        #1;
        if (count !== 8'd5) begin
            errors = errors + 1;
            $error("FAIL: count=%0d, expected 5", count);
        end

        en = 0;
        repeat (2) @(posedge clk);
        #1;
        if (count !== 8'd5) begin
            errors = errors + 1;
            $error("FAIL: count changed while disabled: %0d", count);
        end

        if (errors == 0) $display("PASS: sv_testbench_tests_veryl_counter");
        done = 1;
        $finish;
    end
endmodule
`}],testbench:`import { describe, it, expect } from "vitest";

// The checks themselves live in src/Tb.sv (SystemVerilog); this file
// only runs that testbench and asserts on what it reported.
describe("Tb (SystemVerilog testbench, Veryl Counter)", () => {
    it("passes the SystemVerilog testbench", async () => {
        const result = await TimedTestbench.run("Tb", { fourState: true });

        expect(result.error).toBeNull();
        expect(result.finished).toBe(true);
        expect(result.passed).toBe(true);
        expect(result.signals.errors).toBe("0");
        expect(result.signals.done).toBe("1");
        expect(result.signals.count).toBe("5");
        expect(result.output).toContain("PASS: sv_testbench_tests_veryl_counter");
    });
});
`},sv_tb_standalone:{top:`CounterTb`,files:[{path:`src/CounterTb.sv`,content:`// Pure SystemVerilog timed testbench — no TypeScript test file required.
// Click Run to execute \`CounterTb\` directly in Celox WASM (4-state by default).
module CounterTb;
    timeunit 1ns;
    timeprecision 1ns;

    logic       clk;
    logic       rst_n;
    logic       en;
    logic [7:0] count;
    logic [7:0] uninit_sig;
    int         errors = 0;

    Counter dut (
        .clk   (clk),
        .rst_n (rst_n),
        .en    (en),
        .count (count)
    );

    always #5 clk = ~clk;

    initial begin
        clk = 0;
        rst_n = 0;
        en = 0;

        // In 4-state mode, unassigned logic starts as X.
        if (uninit_sig !== 8'hxx) begin
            $error("FAIL: expected uninit_sig to be 8'hxx, got %b", uninit_sig);
            errors = errors + 1;
        end

        #12 rst_n = 1;
        en = 1;
        repeat (5) @(posedge clk);
        #1;
        if (count !== 8'd5) begin
            $error("FAIL: count=%0d, expected 5", count);
            errors = errors + 1;
        end

        en = 0;
        repeat (2) @(posedge clk);
        #1;
        if (count !== 8'd5) begin
            $error("FAIL: count changed while disabled: %0d", count);
            errors = errors + 1;
        end

        if (errors == 0) begin
            $display("PASS: Counter reached %0d and held steady at t=%0t", count, $time);
        end
        $finish;
    end
endmodule

module Counter (
    input  logic       clk,
    input  logic       rst_n,
    input  logic       en,
    output logic [7:0] count
);
    always_ff @(posedge clk or negedge rst_n) begin
        if (!rst_n) begin
            count <= 8'd0;
        end else if (en) begin
            count <= count + 8'd1;
        end
    end
endmodule
`}]}},F;{let e=F||={};e[e.NONE=0]=`NONE`,e[e._abstract=1]=`_abstract`,e[e._accessor=2]=`_accessor`,e[e._as=3]=`_as`,e[e._assert=4]=`_assert`,e[e._asserts=5]=`_asserts`,e[e._async=6]=`_async`,e[e._await=7]=`_await`,e[e._checks=8]=`_checks`,e[e._constructor=9]=`_constructor`,e[e._declare=10]=`_declare`,e[e._enum=11]=`_enum`,e[e._exports=12]=`_exports`,e[e._from=13]=`_from`,e[e._get=14]=`_get`,e[e._global=15]=`_global`,e[e._implements=16]=`_implements`,e[e._infer=17]=`_infer`,e[e._interface=18]=`_interface`,e[e._is=19]=`_is`,e[e._keyof=20]=`_keyof`,e[e._mixins=21]=`_mixins`,e[e._module=22]=`_module`,e[e._namespace=23]=`_namespace`,e[e._of=24]=`_of`,e[e._opaque=25]=`_opaque`,e[e._out=26]=`_out`,e[e._override=27]=`_override`,e[e._private=28]=`_private`,e[e._protected=29]=`_protected`,e[e._proto=30]=`_proto`,e[e._public=31]=`_public`,e[e._readonly=32]=`_readonly`,e[e._require=33]=`_require`,e[e._satisfies=34]=`_satisfies`,e[e._set=35]=`_set`,e[e._static=36]=`_static`,e[e._symbol=37]=`_symbol`,e[e._type=38]=`_type`,e[e._unique=39]=`_unique`,e[e._using=40]=`_using`}var I;{let e=I||={};e[e.PRECEDENCE_MASK=15]=`PRECEDENCE_MASK`,e[e.IS_KEYWORD=16]=`IS_KEYWORD`,e[e.IS_ASSIGN=32]=`IS_ASSIGN`,e[e.IS_RIGHT_ASSOCIATIVE=64]=`IS_RIGHT_ASSOCIATIVE`,e[e.IS_PREFIX=128]=`IS_PREFIX`,e[e.IS_POSTFIX=256]=`IS_POSTFIX`,e[e.IS_EXPRESSION_START=512]=`IS_EXPRESSION_START`,e[e.num=512]=`num`,e[e.bigint=1536]=`bigint`,e[e.decimal=2560]=`decimal`,e[e.regexp=3584]=`regexp`,e[e.string=4608]=`string`,e[e.name=5632]=`name`,e[e.eof=6144]=`eof`,e[e.bracketL=7680]=`bracketL`,e[e.bracketR=8192]=`bracketR`,e[e.braceL=9728]=`braceL`,e[e.braceBarL=10752]=`braceBarL`,e[e.braceR=11264]=`braceR`,e[e.braceBarR=12288]=`braceBarR`,e[e.parenL=13824]=`parenL`,e[e.parenR=14336]=`parenR`,e[e.comma=15360]=`comma`,e[e.semi=16384]=`semi`,e[e.colon=17408]=`colon`,e[e.doubleColon=18432]=`doubleColon`,e[e.dot=19456]=`dot`,e[e.question=20480]=`question`,e[e.questionDot=21504]=`questionDot`,e[e.arrow=22528]=`arrow`,e[e.template=23552]=`template`,e[e.ellipsis=24576]=`ellipsis`,e[e.backQuote=25600]=`backQuote`,e[e.dollarBraceL=27136]=`dollarBraceL`,e[e.at=27648]=`at`,e[e.hash=29184]=`hash`,e[e.eq=29728]=`eq`,e[e.assign=30752]=`assign`,e[e.preIncDec=32640]=`preIncDec`,e[e.postIncDec=33664]=`postIncDec`,e[e.bang=34432]=`bang`,e[e.tilde=35456]=`tilde`,e[e.pipeline=35841]=`pipeline`,e[e.nullishCoalescing=36866]=`nullishCoalescing`,e[e.logicalOR=37890]=`logicalOR`,e[e.logicalAND=38915]=`logicalAND`,e[e.bitwiseOR=39940]=`bitwiseOR`,e[e.bitwiseXOR=40965]=`bitwiseXOR`,e[e.bitwiseAND=41990]=`bitwiseAND`,e[e.equality=43015]=`equality`,e[e.lessThan=44040]=`lessThan`,e[e.greaterThan=45064]=`greaterThan`,e[e.relationalOrEqual=46088]=`relationalOrEqual`,e[e.bitShiftL=47113]=`bitShiftL`,e[e.bitShiftR=48137]=`bitShiftR`,e[e.plus=49802]=`plus`,e[e.minus=50826]=`minus`,e[e.modulo=51723]=`modulo`,e[e.star=52235]=`star`,e[e.slash=53259]=`slash`,e[e.exponent=54348]=`exponent`,e[e.jsxName=55296]=`jsxName`,e[e.jsxText=56320]=`jsxText`,e[e.jsxEmptyText=57344]=`jsxEmptyText`,e[e.jsxTagStart=58880]=`jsxTagStart`,e[e.jsxTagEnd=59392]=`jsxTagEnd`,e[e.typeParameterStart=60928]=`typeParameterStart`,e[e.nonNullAssertion=61440]=`nonNullAssertion`,e[e._break=62480]=`_break`,e[e._case=63504]=`_case`,e[e._catch=64528]=`_catch`,e[e._continue=65552]=`_continue`,e[e._debugger=66576]=`_debugger`,e[e._default=67600]=`_default`,e[e._do=68624]=`_do`,e[e._else=69648]=`_else`,e[e._finally=70672]=`_finally`,e[e._for=71696]=`_for`,e[e._function=73232]=`_function`,e[e._if=73744]=`_if`,e[e._return=74768]=`_return`,e[e._switch=75792]=`_switch`,e[e._throw=77456]=`_throw`,e[e._try=77840]=`_try`,e[e._var=78864]=`_var`,e[e._let=79888]=`_let`,e[e._const=80912]=`_const`,e[e._while=81936]=`_while`,e[e._with=82960]=`_with`,e[e._new=84496]=`_new`,e[e._this=85520]=`_this`,e[e._super=86544]=`_super`,e[e._class=87568]=`_class`,e[e._extends=88080]=`_extends`,e[e._export=89104]=`_export`,e[e._import=90640]=`_import`,e[e._yield=91664]=`_yield`,e[e._null=92688]=`_null`,e[e._true=93712]=`_true`,e[e._false=94736]=`_false`,e[e._in=95256]=`_in`,e[e._instanceof=96280]=`_instanceof`,e[e._typeof=97936]=`_typeof`,e[e._void=98960]=`_void`,e[e._delete=99984]=`_delete`,e[e._async=100880]=`_async`,e[e._get=101904]=`_get`,e[e._set=102928]=`_set`,e[e._declare=103952]=`_declare`,e[e._readonly=104976]=`_readonly`,e[e._abstract=106e3]=`_abstract`,e[e._static=107024]=`_static`,e[e._public=107536]=`_public`,e[e._private=108560]=`_private`,e[e._protected=109584]=`_protected`,e[e._override=110608]=`_override`,e[e._as=112144]=`_as`,e[e._enum=113168]=`_enum`,e[e._type=114192]=`_type`,e[e._implements=115216]=`_implements`}function i2(e){switch(e){case I.num:return`num`;case I.bigint:return`bigint`;case I.decimal:return`decimal`;case I.regexp:return`regexp`;case I.string:return`string`;case I.name:return`name`;case I.eof:return`eof`;case I.bracketL:return`[`;case I.bracketR:return`]`;case I.braceL:return`{`;case I.braceBarL:return`{|`;case I.braceR:return`}`;case I.braceBarR:return`|}`;case I.parenL:return`(`;case I.parenR:return`)`;case I.comma:return`,`;case I.semi:return`;`;case I.colon:return`:`;case I.doubleColon:return`::`;case I.dot:return`.`;case I.question:return`?`;case I.questionDot:return`?.`;case I.arrow:return`=>`;case I.template:return`template`;case I.ellipsis:return`...`;case I.backQuote:return"`";case I.dollarBraceL:return"${";case I.at:return`@`;case I.hash:return`#`;case I.eq:return`=`;case I.assign:return`_=`;case I.preIncDec:case I.postIncDec:return`++/--`;case I.bang:return`!`;case I.tilde:return`~`;case I.pipeline:return`|>`;case I.nullishCoalescing:return`??`;case I.logicalOR:return`||`;case I.logicalAND:return`&&`;case I.bitwiseOR:return`|`;case I.bitwiseXOR:return`^`;case I.bitwiseAND:return`&`;case I.equality:return`==/!=`;case I.lessThan:return`<`;case I.greaterThan:return`>`;case I.relationalOrEqual:return`<=/>=`;case I.bitShiftL:return`<<`;case I.bitShiftR:return`>>/>>>`;case I.plus:return`+`;case I.minus:return`-`;case I.modulo:return`%`;case I.star:return`*`;case I.slash:return`/`;case I.exponent:return`**`;case I.jsxName:return`jsxName`;case I.jsxText:return`jsxText`;case I.jsxEmptyText:return`jsxEmptyText`;case I.jsxTagStart:return`jsxTagStart`;case I.jsxTagEnd:return`jsxTagEnd`;case I.typeParameterStart:return`typeParameterStart`;case I.nonNullAssertion:return`nonNullAssertion`;case I._break:return`break`;case I._case:return`case`;case I._catch:return`catch`;case I._continue:return`continue`;case I._debugger:return`debugger`;case I._default:return`default`;case I._do:return`do`;case I._else:return`else`;case I._finally:return`finally`;case I._for:return`for`;case I._function:return`function`;case I._if:return`if`;case I._return:return`return`;case I._switch:return`switch`;case I._throw:return`throw`;case I._try:return`try`;case I._var:return`var`;case I._let:return`let`;case I._const:return`const`;case I._while:return`while`;case I._with:return`with`;case I._new:return`new`;case I._this:return`this`;case I._super:return`super`;case I._class:return`class`;case I._extends:return`extends`;case I._export:return`export`;case I._import:return`import`;case I._yield:return`yield`;case I._null:return`null`;case I._true:return`true`;case I._false:return`false`;case I._in:return`in`;case I._instanceof:return`instanceof`;case I._typeof:return`typeof`;case I._void:return`void`;case I._delete:return`delete`;case I._async:return`async`;case I._get:return`get`;case I._set:return`set`;case I._declare:return`declare`;case I._readonly:return`readonly`;case I._abstract:return`abstract`;case I._static:return`static`;case I._public:return`public`;case I._private:return`private`;case I._protected:return`protected`;case I._override:return`override`;case I._as:return`as`;case I._enum:return`enum`;case I._type:return`type`;case I._implements:return`implements`;default:return``}}var a2=class{constructor(e,t,n){this.startTokenIndex=e,this.endTokenIndex=t,this.isFunctionScope=n}},o2=class{constructor(e,t,n,r,i,a,o,s,c,l,u,d,f){this.potentialArrowAt=e,this.noAnonFunctionType=t,this.inDisallowConditionalTypesContext=n,this.tokensLength=r,this.scopesLength=i,this.pos=a,this.type=o,this.contextualKeyword=s,this.start=c,this.end=l,this.isType=u,this.scopeDepth=d,this.error=f}},s2=class e{constructor(){e.prototype.__init.call(this),e.prototype.__init2.call(this),e.prototype.__init3.call(this),e.prototype.__init4.call(this),e.prototype.__init5.call(this),e.prototype.__init6.call(this),e.prototype.__init7.call(this),e.prototype.__init8.call(this),e.prototype.__init9.call(this),e.prototype.__init10.call(this),e.prototype.__init11.call(this),e.prototype.__init12.call(this),e.prototype.__init13.call(this)}__init(){this.potentialArrowAt=-1}__init2(){this.noAnonFunctionType=!1}__init3(){this.inDisallowConditionalTypesContext=!1}__init4(){this.tokens=[]}__init5(){this.scopes=[]}__init6(){this.pos=0}__init7(){this.type=I.eof}__init8(){this.contextualKeyword=F.NONE}__init9(){this.start=0}__init10(){this.end=0}__init11(){this.isType=!1}__init12(){this.scopeDepth=0}__init13(){this.error=null}snapshot(){return new o2(this.potentialArrowAt,this.noAnonFunctionType,this.inDisallowConditionalTypesContext,this.tokens.length,this.scopes.length,this.pos,this.type,this.contextualKeyword,this.start,this.end,this.isType,this.scopeDepth,this.error)}restoreFromSnapshot(e){this.potentialArrowAt=e.potentialArrowAt,this.noAnonFunctionType=e.noAnonFunctionType,this.inDisallowConditionalTypesContext=e.inDisallowConditionalTypesContext,this.tokens.length=e.tokensLength,this.scopes.length=e.scopesLength,this.pos=e.pos,this.type=e.type,this.contextualKeyword=e.contextualKeyword,this.start=e.start,this.end=e.end,this.isType=e.isType,this.scopeDepth=e.scopeDepth,this.error=e.error}},L;{let e=L||={};e[e.backSpace=8]=`backSpace`,e[e.lineFeed=10]=`lineFeed`,e[e.tab=9]=`tab`,e[e.carriageReturn=13]=`carriageReturn`,e[e.shiftOut=14]=`shiftOut`,e[e.space=32]=`space`,e[e.exclamationMark=33]=`exclamationMark`,e[e.quotationMark=34]=`quotationMark`,e[e.numberSign=35]=`numberSign`,e[e.dollarSign=36]=`dollarSign`,e[e.percentSign=37]=`percentSign`,e[e.ampersand=38]=`ampersand`,e[e.apostrophe=39]=`apostrophe`,e[e.leftParenthesis=40]=`leftParenthesis`,e[e.rightParenthesis=41]=`rightParenthesis`,e[e.asterisk=42]=`asterisk`,e[e.plusSign=43]=`plusSign`,e[e.comma=44]=`comma`,e[e.dash=45]=`dash`,e[e.dot=46]=`dot`,e[e.slash=47]=`slash`,e[e.digit0=48]=`digit0`,e[e.digit1=49]=`digit1`,e[e.digit2=50]=`digit2`,e[e.digit3=51]=`digit3`,e[e.digit4=52]=`digit4`,e[e.digit5=53]=`digit5`,e[e.digit6=54]=`digit6`,e[e.digit7=55]=`digit7`,e[e.digit8=56]=`digit8`,e[e.digit9=57]=`digit9`,e[e.colon=58]=`colon`,e[e.semicolon=59]=`semicolon`,e[e.lessThan=60]=`lessThan`,e[e.equalsTo=61]=`equalsTo`,e[e.greaterThan=62]=`greaterThan`,e[e.questionMark=63]=`questionMark`,e[e.atSign=64]=`atSign`,e[e.uppercaseA=65]=`uppercaseA`,e[e.uppercaseB=66]=`uppercaseB`,e[e.uppercaseC=67]=`uppercaseC`,e[e.uppercaseD=68]=`uppercaseD`,e[e.uppercaseE=69]=`uppercaseE`,e[e.uppercaseF=70]=`uppercaseF`,e[e.uppercaseG=71]=`uppercaseG`,e[e.uppercaseH=72]=`uppercaseH`,e[e.uppercaseI=73]=`uppercaseI`,e[e.uppercaseJ=74]=`uppercaseJ`,e[e.uppercaseK=75]=`uppercaseK`,e[e.uppercaseL=76]=`uppercaseL`,e[e.uppercaseM=77]=`uppercaseM`,e[e.uppercaseN=78]=`uppercaseN`,e[e.uppercaseO=79]=`uppercaseO`,e[e.uppercaseP=80]=`uppercaseP`,e[e.uppercaseQ=81]=`uppercaseQ`,e[e.uppercaseR=82]=`uppercaseR`,e[e.uppercaseS=83]=`uppercaseS`,e[e.uppercaseT=84]=`uppercaseT`,e[e.uppercaseU=85]=`uppercaseU`,e[e.uppercaseV=86]=`uppercaseV`,e[e.uppercaseW=87]=`uppercaseW`,e[e.uppercaseX=88]=`uppercaseX`,e[e.uppercaseY=89]=`uppercaseY`,e[e.uppercaseZ=90]=`uppercaseZ`,e[e.leftSquareBracket=91]=`leftSquareBracket`,e[e.backslash=92]=`backslash`,e[e.rightSquareBracket=93]=`rightSquareBracket`,e[e.caret=94]=`caret`,e[e.underscore=95]=`underscore`,e[e.graveAccent=96]=`graveAccent`,e[e.lowercaseA=97]=`lowercaseA`,e[e.lowercaseB=98]=`lowercaseB`,e[e.lowercaseC=99]=`lowercaseC`,e[e.lowercaseD=100]=`lowercaseD`,e[e.lowercaseE=101]=`lowercaseE`,e[e.lowercaseF=102]=`lowercaseF`,e[e.lowercaseG=103]=`lowercaseG`,e[e.lowercaseH=104]=`lowercaseH`,e[e.lowercaseI=105]=`lowercaseI`,e[e.lowercaseJ=106]=`lowercaseJ`,e[e.lowercaseK=107]=`lowercaseK`,e[e.lowercaseL=108]=`lowercaseL`,e[e.lowercaseM=109]=`lowercaseM`,e[e.lowercaseN=110]=`lowercaseN`,e[e.lowercaseO=111]=`lowercaseO`,e[e.lowercaseP=112]=`lowercaseP`,e[e.lowercaseQ=113]=`lowercaseQ`,e[e.lowercaseR=114]=`lowercaseR`,e[e.lowercaseS=115]=`lowercaseS`,e[e.lowercaseT=116]=`lowercaseT`,e[e.lowercaseU=117]=`lowercaseU`,e[e.lowercaseV=118]=`lowercaseV`,e[e.lowercaseW=119]=`lowercaseW`,e[e.lowercaseX=120]=`lowercaseX`,e[e.lowercaseY=121]=`lowercaseY`,e[e.lowercaseZ=122]=`lowercaseZ`,e[e.leftCurlyBrace=123]=`leftCurlyBrace`,e[e.verticalBar=124]=`verticalBar`,e[e.rightCurlyBrace=125]=`rightCurlyBrace`,e[e.tilde=126]=`tilde`,e[e.nonBreakingSpace=160]=`nonBreakingSpace`,e[e.oghamSpaceMark=5760]=`oghamSpaceMark`,e[e.lineSeparator=8232]=`lineSeparator`,e[e.paragraphSeparator=8233]=`paragraphSeparator`}var c2,R,z,B,V,l2;function u2(){return l2++}function d2(e){if(`pos`in e){let t=p2(e.pos);e.message+=` (${t.line}:${t.column})`,e.loc=t}return e}var f2=class{constructor(e,t){this.line=e,this.column=t}};function p2(e){let t=1,n=1;for(let r=0;r<e;r++)V.charCodeAt(r)===L.lineFeed?(t++,n=1):n++;return new f2(t,n)}function m2(e,t,n,r){V=e,B=new s2,l2=1,c2=t,R=n,z=r}function H(e){return B.contextualKeyword===e}function h2(e){let t=_4();return t.type===I.name&&t.contextualKeyword===e}function g2(e){return B.contextualKeyword===e&&Y(I.name)}function _2(e){g2(e)||W()}function v2(){return X(I.eof)||X(I.braceR)||y2()}function y2(){let e=B.tokens[B.tokens.length-1],t=e?e.end:0;for(let e=t;e<B.start;e++){let t=V.charCodeAt(e);if(t===L.lineFeed||t===L.carriageReturn||t===8232||t===8233)return!0}return!1}function b2(){let e=v4();for(let t=B.end;t<e;t++){let e=V.charCodeAt(t);if(e===L.lineFeed||e===L.carriageReturn||e===8232||e===8233)return!0}return!1}function x2(){return Y(I.semi)||v2()}function S2(){x2()||W(`Unexpected token, expected ";"`)}function U(e){Y(e)||W(`Unexpected token, expected "${i2(e)}"`)}function W(e=`Unexpected token`,t=B.start){if(B.error)return;let n=SyntaxError(e);n.pos=t,B.error=n,B.pos=V.length,Z(I.eof)}var C2=[9,11,12,L.space,L.nonBreakingSpace,L.oghamSpaceMark,8192,8193,8194,8195,8196,8197,8198,8199,8200,8201,8202,8239,8287,12288,65279],w2=/(?:\s|\/\/.*|\/\*[^]*?\*\/)*/g,T2=new Uint8Array(65536);for(let e of C2)T2[e]=1;function E2(e){if(e<48)return e===36;if(e<58)return!0;if(e<65)return!1;if(e<91)return!0;if(e<97)return e===95;if(e<123)return!0;if(e<128)return!1;throw Error(`Should not be called with non-ASCII char code.`)}var e4=new Uint8Array(65536);for(let e=0;e<128;e++)e4[e]=+!!E2(e);for(let e=128;e<65536;e++)e4[e]=1;for(let e of C2)e4[e]=0;e4[8232]=0,e4[8233]=0;var t4=e4.slice();for(let e=L.digit0;e<=L.digit9;e++)t4[e]=0;var n4=new Int32Array([-1,27,783,918,1755,2376,2862,3483,-1,3699,-1,4617,4752,4833,5130,5508,5940,-1,6480,6939,7749,8181,8451,8613,-1,8829,-1,-1,-1,54,243,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,432,-1,-1,-1,675,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,81,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,108,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,135,-1,-1,-1,-1,-1,-1,-1,-1,-1,162,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,189,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,216,-1,-1,-1,-1,-1,-1,F._abstract<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,270,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,297,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,324,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,351,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,378,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,405,-1,-1,-1,-1,-1,-1,-1,-1,F._accessor<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,F._as<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,459,-1,-1,-1,-1,-1,594,-1,-1,-1,-1,-1,-1,486,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,513,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,540,-1,-1,-1,-1,-1,-1,F._assert<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,567,-1,-1,-1,-1,-1,-1,-1,F._asserts<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,621,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,648,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,F._async<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,702,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,729,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,756,-1,-1,-1,-1,-1,-1,F._await<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,810,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,837,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,864,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,891,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(I._break<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,945,-1,-1,-1,-1,-1,-1,1107,-1,-1,-1,1242,-1,-1,1350,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,972,1026,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,999,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(I._case<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1053,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1080,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(I._catch<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1134,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1161,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1188,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1215,-1,-1,-1,-1,-1,-1,-1,F._checks<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1269,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1296,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1323,-1,-1,-1,-1,-1,-1,-1,(I._class<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1377,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1404,1620,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1431,-1,-1,-1,-1,-1,-1,(I._const<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1458,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1485,-1,-1,-1,-1,-1,-1,-1,-1,1512,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1539,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1566,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1593,-1,-1,-1,-1,-1,-1,-1,-1,F._constructor<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1647,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1674,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1701,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1728,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(I._continue<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1782,-1,-1,-1,-1,-1,-1,-1,-1,-1,2349,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1809,1971,-1,-1,2106,-1,-1,-1,-1,-1,2241,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1836,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1863,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1890,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1917,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1944,-1,-1,-1,-1,-1,-1,-1,-1,(I._debugger<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1998,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2025,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2052,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2079,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,F._declare<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2133,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2160,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2187,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2214,-1,-1,-1,-1,-1,-1,(I._default<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2268,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2295,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2322,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(I._delete<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(I._do<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2403,-1,2484,-1,-1,-1,-1,-1,-1,-1,-1,-1,2565,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2430,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2457,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(I._else<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2511,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2538,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,F._enum<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2592,-1,-1,-1,2727,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2619,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2646,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2673,-1,-1,-1,-1,-1,-1,(I._export<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2700,-1,-1,-1,-1,-1,-1,-1,F._exports<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2754,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2781,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2808,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2835,-1,-1,-1,-1,-1,-1,-1,(I._extends<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2889,-1,-1,-1,-1,-1,-1,-1,2997,-1,-1,-1,-1,-1,3159,-1,-1,3213,-1,-1,3294,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2916,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2943,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2970,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(I._false<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3024,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3051,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3078,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3105,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3132,-1,(I._finally<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3186,-1,-1,-1,-1,-1,-1,-1,-1,(I._for<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3240,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3267,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,F._from<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3321,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3348,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3375,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3402,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3429,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3456,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(I._function<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3510,-1,-1,-1,-1,-1,-1,3564,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3537,-1,-1,-1,-1,-1,-1,F._get<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3591,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3618,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3645,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3672,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,F._global<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3726,-1,-1,-1,-1,-1,-1,3753,4077,-1,-1,-1,-1,4590,-1,-1,-1,-1,-1,-1,-1,(I._if<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3780,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3807,-1,-1,3996,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3834,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3861,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3888,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3915,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3942,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3969,-1,-1,-1,-1,-1,-1,-1,F._implements<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4023,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4050,-1,-1,-1,-1,-1,-1,(I._import<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(I._in<<1)+1,-1,-1,-1,-1,-1,4104,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4185,4401,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4131,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4158,-1,-1,-1,-1,-1,-1,-1,-1,F._infer<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4212,-1,-1,-1,-1,-1,-1,-1,4239,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4266,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4293,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4320,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4347,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4374,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(I._instanceof<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4428,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4455,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4482,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4509,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4536,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4563,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,F._interface<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,F._is<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4644,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4671,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4698,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4725,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,F._keyof<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4779,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4806,-1,-1,-1,-1,-1,-1,(I._let<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4860,-1,-1,-1,-1,-1,4995,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4887,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4914,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4941,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4968,-1,-1,-1,-1,-1,-1,-1,F._mixins<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5022,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5049,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5076,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5103,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,F._module<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5157,-1,-1,-1,5373,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5427,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5184,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5211,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5238,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5265,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5292,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5319,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5346,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,F._namespace<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5400,-1,-1,-1,(I._new<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5454,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5481,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(I._null<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5535,-1,-1,-1,-1,-1,-1,-1,-1,-1,5562,-1,-1,-1,-1,5697,5751,-1,-1,-1,-1,F._of<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5589,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5616,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5643,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5670,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,F._opaque<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5724,-1,-1,-1,-1,-1,-1,F._out<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5778,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5805,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5832,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5859,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5886,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5913,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,F._override<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5967,-1,-1,6345,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5994,-1,-1,-1,-1,-1,6129,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6021,-1,-1,-1,-1,-1,6048,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6075,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6102,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,F._private<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6156,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6183,-1,-1,-1,-1,-1,-1,-1,-1,-1,6318,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6210,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6237,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6264,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6291,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,F._protected<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,F._proto<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6372,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6399,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6426,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6453,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,F._public<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6507,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6534,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6696,-1,-1,6831,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6561,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6588,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6615,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6642,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6669,-1,F._readonly<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6723,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6750,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6777,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6804,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,F._require<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6858,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6885,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6912,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(I._return<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6966,-1,-1,-1,7182,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7236,7371,-1,7479,-1,7614,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6993,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7020,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7047,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7074,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7101,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7128,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7155,-1,-1,-1,-1,-1,-1,-1,F._satisfies<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7209,-1,-1,-1,-1,-1,-1,F._set<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7263,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7290,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7317,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7344,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,F._static<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7398,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7425,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7452,-1,-1,-1,-1,-1,-1,-1,-1,(I._super<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7506,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7533,-1,-1,-1,-1,-1,-1,-1,-1,-1,7560,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7587,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(I._switch<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7641,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7668,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7695,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7722,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,F._symbol<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7776,-1,-1,-1,-1,-1,-1,-1,-1,-1,7938,-1,-1,-1,-1,-1,-1,8046,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7803,-1,-1,-1,-1,-1,-1,-1,-1,7857,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7830,-1,-1,-1,-1,-1,-1,-1,(I._this<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7884,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7911,-1,-1,-1,(I._throw<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7965,-1,-1,-1,8019,-1,-1,-1,-1,-1,-1,7992,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(I._true<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(I._try<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8073,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8100,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,F._type<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8127,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8154,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(I._typeof<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8208,-1,-1,-1,-1,8343,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8235,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8262,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8289,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8316,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,F._unique<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8370,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8397,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8424,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,F._using<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8478,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8532,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8505,-1,-1,-1,-1,-1,-1,-1,-1,(I._var<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8559,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8586,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(I._void<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8640,8748,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8667,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8694,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8721,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(I._while<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8775,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8802,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(I._with<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8856,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8883,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8910,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8937,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(I._yield<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1]);function r4(){let e=0,t=0,n=B.pos;for(;n<V.length&&!((t=V.charCodeAt(n))<L.lowercaseA||t>L.lowercaseZ);){let r=n4[e+(t-L.lowercaseA)+1];if(r===-1)break;e=r,n++}let r=n4[e];if(r>-1&&!e4[t])B.pos=n,r&1?Z(r>>>1):Z(I.name,r>>>1);else{for(;n<V.length;){let e=V.charCodeAt(n);if(e4[e])n++;else if(e===L.backslash){if(n+=2,V.charCodeAt(n)===L.leftCurlyBrace){for(;n<V.length&&V.charCodeAt(n)!==L.rightCurlyBrace;)n++;n++}}else if(e===L.atSign&&V.charCodeAt(n+1)===L.atSign)n+=2;else break}B.pos=n,Z(I.name)}}var G;{let e=G||={};e[e.Access=0]=`Access`,e[e.ExportAccess=1]=`ExportAccess`,e[e.TopLevelDeclaration=2]=`TopLevelDeclaration`,e[e.FunctionScopedDeclaration=3]=`FunctionScopedDeclaration`,e[e.BlockScopedDeclaration=4]=`BlockScopedDeclaration`,e[e.ObjectShorthandTopLevelDeclaration=5]=`ObjectShorthandTopLevelDeclaration`,e[e.ObjectShorthandFunctionScopedDeclaration=6]=`ObjectShorthandFunctionScopedDeclaration`,e[e.ObjectShorthandBlockScopedDeclaration=7]=`ObjectShorthandBlockScopedDeclaration`,e[e.ObjectShorthand=8]=`ObjectShorthand`,e[e.ImportDeclaration=9]=`ImportDeclaration`,e[e.ObjectKey=10]=`ObjectKey`,e[e.ImportAccess=11]=`ImportAccess`}var i4;{let e=i4||={};e[e.NoChildren=0]=`NoChildren`,e[e.OneChild=1]=`OneChild`,e[e.StaticChildren=2]=`StaticChildren`,e[e.KeyAfterPropSpread=3]=`KeyAfterPropSpread`}function a4(e){let t=e.identifierRole;return t===G.TopLevelDeclaration||t===G.FunctionScopedDeclaration||t===G.BlockScopedDeclaration||t===G.ObjectShorthandTopLevelDeclaration||t===G.ObjectShorthandFunctionScopedDeclaration||t===G.ObjectShorthandBlockScopedDeclaration}function o4(e){let t=e.identifierRole;return t===G.FunctionScopedDeclaration||t===G.BlockScopedDeclaration||t===G.ObjectShorthandFunctionScopedDeclaration||t===G.ObjectShorthandBlockScopedDeclaration}function s4(e){let t=e.identifierRole;return t===G.TopLevelDeclaration||t===G.ObjectShorthandTopLevelDeclaration||t===G.ImportDeclaration}function c4(e){let t=e.identifierRole;return t===G.TopLevelDeclaration||t===G.BlockScopedDeclaration||t===G.ObjectShorthandTopLevelDeclaration||t===G.ObjectShorthandBlockScopedDeclaration}function l4(e){let t=e.identifierRole;return t===G.FunctionScopedDeclaration||t===G.ObjectShorthandFunctionScopedDeclaration}function u4(e){return e.identifierRole===G.ObjectShorthandTopLevelDeclaration||e.identifierRole===G.ObjectShorthandBlockScopedDeclaration||e.identifierRole===G.ObjectShorthandFunctionScopedDeclaration}var d4=class{constructor(){this.type=B.type,this.contextualKeyword=B.contextualKeyword,this.start=B.start,this.end=B.end,this.scopeDepth=B.scopeDepth,this.isType=B.isType,this.identifierRole=null,this.jsxRole=null,this.shadowsGlobal=!1,this.isAsyncOperation=!1,this.contextId=null,this.rhsEndIndex=null,this.isExpression=!1,this.numNullishCoalesceStarts=0,this.numNullishCoalesceEnds=0,this.isOptionalChainStart=!1,this.isOptionalChainEnd=!1,this.subscriptStartIndex=null,this.nullishStartIndex=null}};function K(){B.tokens.push(new d4),x4()}function f4(){B.tokens.push(new d4),B.start=B.pos,h3()}function p4(){B.type===I.assign&&--B.pos,u3()}function q(e){for(let t=B.tokens.length-e;t<B.tokens.length;t++)B.tokens[t].isType=!0;let t=B.isType;return B.isType=!0,t}function J(e){B.isType=e}function Y(e){return X(e)?(K(),!0):!1}function m4(e){let t=B.isType;B.isType=!0,Y(e),B.isType=t}function X(e){return B.type===e}function h4(){let e=B.snapshot();K();let t=B.type;return B.restoreFromSnapshot(e),t}var g4=class{constructor(e,t){this.type=e,this.contextualKeyword=t}};function _4(){let e=B.snapshot();K();let t=B.type,n=B.contextualKeyword;return B.restoreFromSnapshot(e),new g4(t,n)}function v4(){return y4(B.pos)}function y4(e){return w2.lastIndex=e,e+w2.exec(V)[0].length}function b4(){return V.charCodeAt(v4())}function x4(){if(w4(),B.start=B.pos,B.pos>=V.length){let e=B.tokens;e.length>=2&&e[e.length-1].start>=V.length&&e[e.length-2].start>=V.length&&W(`Unexpectedly reached the end of input.`),Z(I.eof)}else{let e=V.charCodeAt(B.pos);t4[e]||e===L.backslash||e===L.atSign&&V.charCodeAt(B.pos+1)===L.atSign?r4():l3(e)}}function S4(){for(;V.charCodeAt(B.pos)!==L.asterisk||V.charCodeAt(B.pos+1)!==L.slash;)if(B.pos++,B.pos>V.length){W(`Unterminated comment`,B.pos-2);return}B.pos+=2}function C4(e){let t=V.charCodeAt(B.pos+=e);if(B.pos<V.length)for(;t!==L.lineFeed&&t!==L.carriageReturn&&t!==L.lineSeparator&&t!==L.paragraphSeparator&&++B.pos<V.length;)t=V.charCodeAt(B.pos)}function w4(){for(;B.pos<V.length;){let e=V.charCodeAt(B.pos);switch(e){case L.carriageReturn:V.charCodeAt(B.pos+1)===L.lineFeed&&++B.pos;case L.lineFeed:case L.lineSeparator:case L.paragraphSeparator:++B.pos;break;case L.slash:switch(V.charCodeAt(B.pos+1)){case L.asterisk:B.pos+=2,S4();break;case L.slash:C4(2);break;default:return}break;default:if(T2[e])++B.pos;else return}}}function Z(e,t=F.NONE){B.end=B.pos,B.type=e,B.contextualKeyword=t}function T4(){let e=V.charCodeAt(B.pos+1);e>=L.digit0&&e<=L.digit9?p3(!0):e===L.dot&&V.charCodeAt(B.pos+2)===L.dot?(B.pos+=3,Z(I.ellipsis)):(++B.pos,Z(I.dot))}function E4(){V.charCodeAt(B.pos+1)===L.equalsTo?Q(I.assign,2):Q(I.slash,1)}function e3(e){let t=e===L.asterisk?I.star:I.modulo,n=1,r=V.charCodeAt(B.pos+1);e===L.asterisk&&r===L.asterisk&&(n++,r=V.charCodeAt(B.pos+2),t=I.exponent),r===L.equalsTo&&V.charCodeAt(B.pos+2)!==L.greaterThan&&(n++,t=I.assign),Q(t,n)}function t3(e){let t=V.charCodeAt(B.pos+1);if(t===e)V.charCodeAt(B.pos+2)===L.equalsTo?Q(I.assign,3):Q(e===L.verticalBar?I.logicalOR:I.logicalAND,2);else{if(e===L.verticalBar){if(t===L.greaterThan){Q(I.pipeline,2);return}if(t===L.rightCurlyBrace&&z){Q(I.braceBarR,2);return}}t===L.equalsTo?Q(I.assign,2):Q(e===L.verticalBar?I.bitwiseOR:I.bitwiseAND,1)}}function n3(){V.charCodeAt(B.pos+1)===L.equalsTo?Q(I.assign,2):Q(I.bitwiseXOR,1)}function r3(e){let t=V.charCodeAt(B.pos+1);t===e?Q(I.preIncDec,2):t===L.equalsTo?Q(I.assign,2):e===L.plusSign?Q(I.plus,1):Q(I.minus,1)}function i3(){let e=V.charCodeAt(B.pos+1);if(e===L.lessThan){if(V.charCodeAt(B.pos+2)===L.equalsTo){Q(I.assign,3);return}B.isType?Q(I.lessThan,1):Q(I.bitShiftL,2)}else e===L.equalsTo?Q(I.relationalOrEqual,2):Q(I.lessThan,1)}function a3(){if(B.isType){Q(I.greaterThan,1);return}let e=V.charCodeAt(B.pos+1);if(e===L.greaterThan){let e=V.charCodeAt(B.pos+2)===L.greaterThan?3:2;if(V.charCodeAt(B.pos+e)===L.equalsTo){Q(I.assign,e+1);return}Q(I.bitShiftR,e)}else e===L.equalsTo?Q(I.relationalOrEqual,2):Q(I.greaterThan,1)}function o3(){B.type===I.greaterThan&&(--B.pos,a3())}function s3(e){let t=V.charCodeAt(B.pos+1);t===L.equalsTo?Q(I.equality,V.charCodeAt(B.pos+2)===L.equalsTo?3:2):e===L.equalsTo&&t===L.greaterThan?(B.pos+=2,Z(I.arrow)):Q(e===L.equalsTo?I.eq:I.bang,1)}function c3(){let e=V.charCodeAt(B.pos+1),t=V.charCodeAt(B.pos+2);e===L.questionMark&&!(z&&B.isType)?t===L.equalsTo?Q(I.assign,3):Q(I.nullishCoalescing,2):e===L.dot&&!(t>=L.digit0&&t<=L.digit9)?(B.pos+=2,Z(I.questionDot)):(++B.pos,Z(I.question))}function l3(e){switch(e){case L.numberSign:++B.pos,Z(I.hash);return;case L.dot:T4();return;case L.leftParenthesis:++B.pos,Z(I.parenL);return;case L.rightParenthesis:++B.pos,Z(I.parenR);return;case L.semicolon:++B.pos,Z(I.semi);return;case L.comma:++B.pos,Z(I.comma);return;case L.leftSquareBracket:++B.pos,Z(I.bracketL);return;case L.rightSquareBracket:++B.pos,Z(I.bracketR);return;case L.leftCurlyBrace:z&&V.charCodeAt(B.pos+1)===L.verticalBar?Q(I.braceBarL,2):(++B.pos,Z(I.braceL));return;case L.rightCurlyBrace:++B.pos,Z(I.braceR);return;case L.colon:V.charCodeAt(B.pos+1)===L.colon?Q(I.doubleColon,2):(++B.pos,Z(I.colon));return;case L.questionMark:c3();return;case L.atSign:++B.pos,Z(I.at);return;case L.graveAccent:++B.pos,Z(I.backQuote);return;case L.digit0:{let e=V.charCodeAt(B.pos+1);if(e===L.lowercaseX||e===L.uppercaseX||e===L.lowercaseO||e===L.uppercaseO||e===L.lowercaseB||e===L.uppercaseB){f3();return}}case L.digit1:case L.digit2:case L.digit3:case L.digit4:case L.digit5:case L.digit6:case L.digit7:case L.digit8:case L.digit9:p3(!1);return;case L.quotationMark:case L.apostrophe:m3(e);return;case L.slash:E4();return;case L.percentSign:case L.asterisk:e3(e);return;case L.verticalBar:case L.ampersand:t3(e);return;case L.caret:n3();return;case L.plusSign:case L.dash:r3(e);return;case L.lessThan:i3();return;case L.greaterThan:a3();return;case L.equalsTo:case L.exclamationMark:s3(e);return;case L.tilde:Q(I.tilde,1);return}W(`Unexpected character '${String.fromCharCode(e)}'`,B.pos)}function Q(e,t){B.pos+=t,Z(e)}function u3(){let e=B.pos,t=!1,n=!1;for(;;){if(B.pos>=V.length){W(`Unterminated regular expression`,e);return}let r=V.charCodeAt(B.pos);if(t)t=!1;else{if(r===L.leftSquareBracket)n=!0;else if(r===L.rightSquareBracket&&n)n=!1;else if(r===L.slash&&!n)break;t=r===L.backslash}++B.pos}++B.pos,g3(),Z(I.regexp)}function d3(){for(;;){let e=V.charCodeAt(B.pos);if(e>=L.digit0&&e<=L.digit9||e===L.underscore)B.pos++;else break}}function f3(){for(B.pos+=2;;){let e=V.charCodeAt(B.pos);if(e>=L.digit0&&e<=L.digit9||e>=L.lowercaseA&&e<=L.lowercaseF||e>=L.uppercaseA&&e<=L.uppercaseF||e===L.underscore)B.pos++;else break}V.charCodeAt(B.pos)===L.lowercaseN?(++B.pos,Z(I.bigint)):Z(I.num)}function p3(e){let t=!1,n=!1;e||d3();let r=V.charCodeAt(B.pos);r===L.dot&&(++B.pos,d3(),r=V.charCodeAt(B.pos)),(r===L.uppercaseE||r===L.lowercaseE)&&(((r=V.charCodeAt(++B.pos))===L.plusSign||r===L.dash)&&++B.pos,d3(),r=V.charCodeAt(B.pos)),r===L.lowercaseN?(++B.pos,t=!0):r===L.lowercaseM&&(++B.pos,n=!0),Z(t?I.bigint:n?I.decimal:I.num)}function m3(e){for(B.pos++;;){if(B.pos>=V.length){W(`Unterminated string constant`);return}let t=V.charCodeAt(B.pos);if(t===L.backslash)B.pos++;else if(t===e)break;B.pos++}B.pos++,Z(I.string)}function h3(){for(;;){if(B.pos>=V.length){W(`Unterminated template`);return}let e=V.charCodeAt(B.pos);if(e===L.graveAccent||e===L.dollarSign&&V.charCodeAt(B.pos+1)===L.leftCurlyBrace){if(B.pos===B.start&&X(I.template)){if(e===L.dollarSign){B.pos+=2,Z(I.dollarBraceL);return}++B.pos,Z(I.backQuote);return}Z(I.template);return}e===L.backslash&&B.pos++,B.pos++}}function g3(){for(;B.pos<V.length;){let e=V.charCodeAt(B.pos);if(e4[e])B.pos++;else if(e===L.backslash){if(B.pos+=2,V.charCodeAt(B.pos)===L.leftCurlyBrace){for(;B.pos<V.length&&V.charCodeAt(B.pos)!==L.rightCurlyBrace;)B.pos++;B.pos++}}else break}}function _3(e,t=e.currentIndex()){let n=t+1;if(v3(e,n)){let r=e.identifierNameAtIndex(t);return{isType:!1,leftName:r,rightName:r,endIndex:n}}if(n++,v3(e,n))return{isType:!0,leftName:null,rightName:null,endIndex:n};if(n++,v3(e,n))return{isType:!1,leftName:e.identifierNameAtIndex(t),rightName:e.identifierNameAtIndex(t+2),endIndex:n};if(n++,v3(e,n))return{isType:!0,leftName:null,rightName:null,endIndex:n};throw Error(`Unexpected import/export specifier at ${t}`)}function v3(e,t){let n=e.tokens[t];return n.type===I.braceR||n.type===I.comma}var y3=new Map([[`quot`,`"`],[`amp`,`&`],[`apos`,`'`],[`lt`,`<`],[`gt`,`>`],[`nbsp`,`\xA0`],[`iexcl`,`¡`],[`cent`,`¢`],[`pound`,`£`],[`curren`,`¤`],[`yen`,`¥`],[`brvbar`,`¦`],[`sect`,`§`],[`uml`,`¨`],[`copy`,`©`],[`ordf`,`ª`],[`laquo`,`«`],[`not`,`¬`],[`shy`,`­`],[`reg`,`®`],[`macr`,`¯`],[`deg`,`°`],[`plusmn`,`±`],[`sup2`,`²`],[`sup3`,`³`],[`acute`,`´`],[`micro`,`µ`],[`para`,`¶`],[`middot`,`·`],[`cedil`,`¸`],[`sup1`,`¹`],[`ordm`,`º`],[`raquo`,`»`],[`frac14`,`¼`],[`frac12`,`½`],[`frac34`,`¾`],[`iquest`,`¿`],[`Agrave`,`À`],[`Aacute`,`Á`],[`Acirc`,`Â`],[`Atilde`,`Ã`],[`Auml`,`Ä`],[`Aring`,`Å`],[`AElig`,`Æ`],[`Ccedil`,`Ç`],[`Egrave`,`È`],[`Eacute`,`É`],[`Ecirc`,`Ê`],[`Euml`,`Ë`],[`Igrave`,`Ì`],[`Iacute`,`Í`],[`Icirc`,`Î`],[`Iuml`,`Ï`],[`ETH`,`Ð`],[`Ntilde`,`Ñ`],[`Ograve`,`Ò`],[`Oacute`,`Ó`],[`Ocirc`,`Ô`],[`Otilde`,`Õ`],[`Ouml`,`Ö`],[`times`,`×`],[`Oslash`,`Ø`],[`Ugrave`,`Ù`],[`Uacute`,`Ú`],[`Ucirc`,`Û`],[`Uuml`,`Ü`],[`Yacute`,`Ý`],[`THORN`,`Þ`],[`szlig`,`ß`],[`agrave`,`à`],[`aacute`,`á`],[`acirc`,`â`],[`atilde`,`ã`],[`auml`,`ä`],[`aring`,`å`],[`aelig`,`æ`],[`ccedil`,`ç`],[`egrave`,`è`],[`eacute`,`é`],[`ecirc`,`ê`],[`euml`,`ë`],[`igrave`,`ì`],[`iacute`,`í`],[`icirc`,`î`],[`iuml`,`ï`],[`eth`,`ð`],[`ntilde`,`ñ`],[`ograve`,`ò`],[`oacute`,`ó`],[`ocirc`,`ô`],[`otilde`,`õ`],[`ouml`,`ö`],[`divide`,`÷`],[`oslash`,`ø`],[`ugrave`,`ù`],[`uacute`,`ú`],[`ucirc`,`û`],[`uuml`,`ü`],[`yacute`,`ý`],[`thorn`,`þ`],[`yuml`,`ÿ`],[`OElig`,`Œ`],[`oelig`,`œ`],[`Scaron`,`Š`],[`scaron`,`š`],[`Yuml`,`Ÿ`],[`fnof`,`ƒ`],[`circ`,`ˆ`],[`tilde`,`˜`],[`Alpha`,`Α`],[`Beta`,`Β`],[`Gamma`,`Γ`],[`Delta`,`Δ`],[`Epsilon`,`Ε`],[`Zeta`,`Ζ`],[`Eta`,`Η`],[`Theta`,`Θ`],[`Iota`,`Ι`],[`Kappa`,`Κ`],[`Lambda`,`Λ`],[`Mu`,`Μ`],[`Nu`,`Ν`],[`Xi`,`Ξ`],[`Omicron`,`Ο`],[`Pi`,`Π`],[`Rho`,`Ρ`],[`Sigma`,`Σ`],[`Tau`,`Τ`],[`Upsilon`,`Υ`],[`Phi`,`Φ`],[`Chi`,`Χ`],[`Psi`,`Ψ`],[`Omega`,`Ω`],[`alpha`,`α`],[`beta`,`β`],[`gamma`,`γ`],[`delta`,`δ`],[`epsilon`,`ε`],[`zeta`,`ζ`],[`eta`,`η`],[`theta`,`θ`],[`iota`,`ι`],[`kappa`,`κ`],[`lambda`,`λ`],[`mu`,`μ`],[`nu`,`ν`],[`xi`,`ξ`],[`omicron`,`ο`],[`pi`,`π`],[`rho`,`ρ`],[`sigmaf`,`ς`],[`sigma`,`σ`],[`tau`,`τ`],[`upsilon`,`υ`],[`phi`,`φ`],[`chi`,`χ`],[`psi`,`ψ`],[`omega`,`ω`],[`thetasym`,`ϑ`],[`upsih`,`ϒ`],[`piv`,`ϖ`],[`ensp`,` `],[`emsp`,` `],[`thinsp`,` `],[`zwnj`,`‌`],[`zwj`,`‍`],[`lrm`,`‎`],[`rlm`,`‏`],[`ndash`,`–`],[`mdash`,`—`],[`lsquo`,`‘`],[`rsquo`,`’`],[`sbquo`,`‚`],[`ldquo`,`“`],[`rdquo`,`”`],[`bdquo`,`„`],[`dagger`,`†`],[`Dagger`,`‡`],[`bull`,`•`],[`hellip`,`…`],[`permil`,`‰`],[`prime`,`′`],[`Prime`,`″`],[`lsaquo`,`‹`],[`rsaquo`,`›`],[`oline`,`‾`],[`frasl`,`⁄`],[`euro`,`€`],[`image`,`ℑ`],[`weierp`,`℘`],[`real`,`ℜ`],[`trade`,`™`],[`alefsym`,`ℵ`],[`larr`,`←`],[`uarr`,`↑`],[`rarr`,`→`],[`darr`,`↓`],[`harr`,`↔`],[`crarr`,`↵`],[`lArr`,`⇐`],[`uArr`,`⇑`],[`rArr`,`⇒`],[`dArr`,`⇓`],[`hArr`,`⇔`],[`forall`,`∀`],[`part`,`∂`],[`exist`,`∃`],[`empty`,`∅`],[`nabla`,`∇`],[`isin`,`∈`],[`notin`,`∉`],[`ni`,`∋`],[`prod`,`∏`],[`sum`,`∑`],[`minus`,`−`],[`lowast`,`∗`],[`radic`,`√`],[`prop`,`∝`],[`infin`,`∞`],[`ang`,`∠`],[`and`,`∧`],[`or`,`∨`],[`cap`,`∩`],[`cup`,`∪`],[`int`,`∫`],[`there4`,`∴`],[`sim`,`∼`],[`cong`,`≅`],[`asymp`,`≈`],[`ne`,`≠`],[`equiv`,`≡`],[`le`,`≤`],[`ge`,`≥`],[`sub`,`⊂`],[`sup`,`⊃`],[`nsub`,`⊄`],[`sube`,`⊆`],[`supe`,`⊇`],[`oplus`,`⊕`],[`otimes`,`⊗`],[`perp`,`⊥`],[`sdot`,`⋅`],[`lceil`,`⌈`],[`rceil`,`⌉`],[`lfloor`,`⌊`],[`rfloor`,`⌋`],[`lang`,`〈`],[`rang`,`〉`],[`loz`,`◊`],[`spades`,`♠`],[`clubs`,`♣`],[`hearts`,`♥`],[`diams`,`♦`]]);function b3(e){let[t,n]=x3(e.jsxPragma||`React.createElement`),[r,i]=x3(e.jsxFragmentPragma||`React.Fragment`);return{base:t,suffix:n,fragmentBase:r,fragmentSuffix:i}}function x3(e){let t=e.indexOf(`.`);return t===-1&&(t=e.length),[e.slice(0,t),e.slice(t)]}var S3=class{getPrefixCode(){return``}getHoistedCode(){return``}getSuffixCode(){return``}},C3=class e extends S3{__init(){this.lastLineNumber=1}__init2(){this.lastIndex=0}__init3(){this.filenameVarName=null}__init4(){this.esmAutomaticImportNameResolutions={}}__init5(){this.cjsAutomaticModuleNameResolutions={}}constructor(t,n,r,i,a){super(),this.rootTransformer=t,this.tokens=n,this.importProcessor=r,this.nameManager=i,this.options=a,e.prototype.__init.call(this),e.prototype.__init2.call(this),e.prototype.__init3.call(this),e.prototype.__init4.call(this),e.prototype.__init5.call(this),this.jsxPragmaInfo=b3(a),this.isAutomaticRuntime=a.jsxRuntime===`automatic`,this.jsxImportSource=a.jsxImportSource||`react`}process(){return this.tokens.matches1(I.jsxTagStart)?(this.processJSXTag(),!0):!1}getPrefixCode(){let e=``;if(this.filenameVarName&&(e+=`const ${this.filenameVarName} = ${JSON.stringify(this.options.filePath||``)};`),this.isAutomaticRuntime){if(this.importProcessor)for(let[t,n]of Object.entries(this.cjsAutomaticModuleNameResolutions))e+=`var ${n} = require("${t}");`;else{let{createElement:t,...n}=this.esmAutomaticImportNameResolutions;t&&(e+=`import {createElement as ${t}} from "${this.jsxImportSource}";`);let r=Object.entries(n).map(([e,t])=>`${e} as ${t}`).join(`, `);if(r){let t=this.jsxImportSource+(this.options.production?`/jsx-runtime`:`/jsx-dev-runtime`);e+=`import {${r}} from "${t}";`}}}return e}processJSXTag(){let{jsxRole:e,start:t}=this.tokens.currentToken(),n=this.options.production?null:this.getElementLocationCode(t);this.isAutomaticRuntime&&e!==i4.KeyAfterPropSpread?this.transformTagToJSXFunc(n,e):this.transformTagToCreateElement(n)}getElementLocationCode(e){return`lineNumber: ${this.getLineNumberForIndex(e)}`}getLineNumberForIndex(e){let t=this.tokens.code;for(;this.lastIndex<e&&this.lastIndex<t.length;)t[this.lastIndex]===`
`&&this.lastLineNumber++,this.lastIndex++;return this.lastLineNumber}transformTagToJSXFunc(e,t){let n=t===i4.StaticChildren;this.tokens.replaceToken(this.getJSXFuncInvocationCode(n));let r=null;if(this.tokens.matches1(I.jsxTagEnd))this.tokens.replaceToken(`${this.getFragmentCode()}, {`),this.processAutomaticChildrenAndEndProps(t);else{if(this.processTagIntro(),this.tokens.appendCode(`, {`),r=this.processProps(!0),this.tokens.matches2(I.slash,I.jsxTagEnd))this.tokens.appendCode(`}`);else if(this.tokens.matches1(I.jsxTagEnd))this.tokens.removeToken(),this.processAutomaticChildrenAndEndProps(t);else throw Error(`Expected either /> or > at the end of the tag.`);r&&this.tokens.appendCode(`, ${r}`)}for(this.options.production||(r===null&&this.tokens.appendCode(`, void 0`),this.tokens.appendCode(`, ${n}, ${this.getDevSource(e)}, this`)),this.tokens.removeInitialToken();!this.tokens.matches1(I.jsxTagEnd);)this.tokens.removeToken();this.tokens.replaceToken(`)`)}transformTagToCreateElement(e){if(this.tokens.replaceToken(this.getCreateElementInvocationCode()),this.tokens.matches1(I.jsxTagEnd))this.tokens.replaceToken(`${this.getFragmentCode()}, null`),this.processChildren(!0);else if(this.processTagIntro(),this.processPropsObjectWithDevInfo(e),!this.tokens.matches2(I.slash,I.jsxTagEnd)){if(this.tokens.matches1(I.jsxTagEnd))this.tokens.removeToken(),this.processChildren(!0);else throw Error(`Expected either /> or > at the end of the tag.`)}for(this.tokens.removeInitialToken();!this.tokens.matches1(I.jsxTagEnd);)this.tokens.removeToken();this.tokens.replaceToken(`)`)}getJSXFuncInvocationCode(e){return this.options.production?e?this.claimAutoImportedFuncInvocation(`jsxs`,`/jsx-runtime`):this.claimAutoImportedFuncInvocation(`jsx`,`/jsx-runtime`):this.claimAutoImportedFuncInvocation(`jsxDEV`,`/jsx-dev-runtime`)}getCreateElementInvocationCode(){if(this.isAutomaticRuntime)return this.claimAutoImportedFuncInvocation(`createElement`,``);{let{jsxPragmaInfo:e}=this;return`${this.importProcessor&&this.importProcessor.getIdentifierReplacement(e.base)||e.base}${e.suffix}(`}}getFragmentCode(){if(this.isAutomaticRuntime)return this.claimAutoImportedName(`Fragment`,this.options.production?`/jsx-runtime`:`/jsx-dev-runtime`);{let{jsxPragmaInfo:e}=this;return(this.importProcessor&&this.importProcessor.getIdentifierReplacement(e.fragmentBase)||e.fragmentBase)+e.fragmentSuffix}}claimAutoImportedFuncInvocation(e,t){let n=this.claimAutoImportedName(e,t);return this.importProcessor?`${n}.call(void 0, `:`${n}(`}claimAutoImportedName(e,t){if(this.importProcessor){let n=this.jsxImportSource+t;return this.cjsAutomaticModuleNameResolutions[n]||(this.cjsAutomaticModuleNameResolutions[n]=this.importProcessor.getFreeIdentifierForPath(n)),`${this.cjsAutomaticModuleNameResolutions[n]}.${e}`}return this.esmAutomaticImportNameResolutions[e]||(this.esmAutomaticImportNameResolutions[e]=this.nameManager.claimFreeName(`_${e}`)),this.esmAutomaticImportNameResolutions[e]}processTagIntro(){let e=this.tokens.currentIndex()+1;for(;this.tokens.tokens[e].isType||!this.tokens.matches2AtIndex(e-1,I.jsxName,I.jsxName)&&!this.tokens.matches2AtIndex(e-1,I.greaterThan,I.jsxName)&&!this.tokens.matches1AtIndex(e,I.braceL)&&!this.tokens.matches1AtIndex(e,I.jsxTagEnd)&&!this.tokens.matches2AtIndex(e,I.slash,I.jsxTagEnd);)e++;if(e===this.tokens.currentIndex()+1){let e=this.tokens.identifierName();w3(e)&&this.tokens.replaceToken(`'${e}'`)}for(;this.tokens.currentIndex()<e;)this.rootTransformer.processToken()}processPropsObjectWithDevInfo(e){let t=this.options.production?``:`__self: this, __source: ${this.getDevSource(e)}`;!this.tokens.matches1(I.jsxName)&&!this.tokens.matches1(I.braceL)?t?this.tokens.appendCode(`, {${t}}`):this.tokens.appendCode(`, null`):(this.tokens.appendCode(`, {`),this.processProps(!1),t?this.tokens.appendCode(` ${t}}`):this.tokens.appendCode(`}`))}processProps(e){let t=null;for(;;){if(this.tokens.matches2(I.jsxName,I.eq)){let n=this.tokens.identifierName();if(e&&n===`key`){t!==null&&this.tokens.appendCode(t.replace(/[^\n]/g,``)),this.tokens.removeToken(),this.tokens.removeToken();let e=this.tokens.snapshot();this.processPropValue(),t=this.tokens.dangerouslyGetAndRemoveCodeSinceSnapshot(e);continue}this.processPropName(n),this.tokens.replaceToken(`: `),this.processPropValue()}else if(this.tokens.matches1(I.jsxName)){let e=this.tokens.identifierName();this.processPropName(e),this.tokens.appendCode(`: true`)}else if(this.tokens.matches1(I.braceL))this.tokens.replaceToken(``),this.rootTransformer.processBalancedCode(),this.tokens.replaceToken(``);else break;this.tokens.appendCode(`,`)}return t}processPropName(e){e.includes(`-`)?this.tokens.replaceToken(`'${e}'`):this.tokens.copyToken()}processPropValue(){this.tokens.matches1(I.braceL)?(this.tokens.replaceToken(``),this.rootTransformer.processBalancedCode(),this.tokens.replaceToken(``)):this.tokens.matches1(I.jsxTagStart)?this.processJSXTag():this.processStringPropValue()}processStringPropValue(){let e=this.tokens.currentToken(),t=this.tokens.code.slice(e.start+1,e.end-1),n=E3(t),r=e6(t);this.tokens.replaceToken(r+n)}processAutomaticChildrenAndEndProps(e){e===i4.StaticChildren?(this.tokens.appendCode(` children: [`),this.processChildren(!1),this.tokens.appendCode(`]}`)):(e===i4.OneChild&&this.tokens.appendCode(` children: `),this.processChildren(!1),this.tokens.appendCode(`}`))}processChildren(e){let t=e;for(;;){if(this.tokens.matches2(I.jsxTagStart,I.slash))return;let e=!1;if(this.tokens.matches1(I.braceL))this.tokens.matches2(I.braceL,I.braceR)?(this.tokens.replaceToken(``),this.tokens.replaceToken(``)):(this.tokens.replaceToken(t?`, `:``),this.rootTransformer.processBalancedCode(),this.tokens.replaceToken(``),e=!0);else if(this.tokens.matches1(I.jsxTagStart))this.tokens.appendCode(t?`, `:``),this.processJSXTag(),e=!0;else if(this.tokens.matches1(I.jsxText)||this.tokens.matches1(I.jsxEmptyText))e=this.processChildTextElement(t);else throw Error(`Unexpected token when processing JSX children.`);e&&(t=!0)}}processChildTextElement(e){let t=this.tokens.currentToken(),n=this.tokens.code.slice(t.start,t.end),r=E3(n),i=T3(n);return i===`""`?(this.tokens.replaceToken(r),!1):(this.tokens.replaceToken(`${e?`, `:``}${i}${r}`),!0)}getDevSource(e){return`{fileName: ${this.getFilenameVarName()}, ${e}}`}getFilenameVarName(){return this.filenameVarName||=this.nameManager.claimFreeName(`_jsxFileName`),this.filenameVarName}};function w3(e){let t=e.charCodeAt(0);return t>=L.lowercaseA&&t<=L.lowercaseZ}function T3(e){let t=``,n=``,r=!1,i=!1;for(let a=0;a<e.length;a++){let o=e[a];if(o===` `||o===`	`||o===`\r`)r||(n+=o);else if(o===`
`)n=``,r=!0;else{if(i&&r&&(t+=` `),t+=n,n=``,o===`&`){let{entity:n,newI:r}=t6(e,a+1);a=r-1,t+=n}else t+=o;i=!0,r=!1}}return r||(t+=n),JSON.stringify(t)}function E3(e){let t=0,n=0;for(let r of e)r===`
`?(t++,n=0):r===` `&&n++;return`
`.repeat(t)+` `.repeat(n)}function e6(e){let t=``;for(let n=0;n<e.length;n++){let r=e[n];if(r===`
`){if(/\s/.test(e[n+1]))for(t+=` `;n<e.length&&/\s/.test(e[n+1]);)n++;else t+=`
`}else if(r===`&`){let{entity:r,newI:i}=t6(e,n+1);t+=r,n=i-1}else t+=r}return JSON.stringify(t)}function t6(e,t){let n=``,r=0,i,a=t;if(e[a]===`#`){let t=10,n;if(a++,e[a]===`x`)for(t=16,a++,n=a;a<e.length&&r6(e.charCodeAt(a));)a++;else for(n=a;a<e.length&&n6(e.charCodeAt(a));)a++;if(e[a]===`;`){let r=e.slice(n,a);r&&(a++,i=String.fromCodePoint(parseInt(r,t)))}}else for(;a<e.length&&r++<10;){let t=e[a];if(a++,t===`;`){i=y3.get(n);break}n+=t}return i?{entity:i,newI:a}:{entity:`&`,newI:t}}function n6(e){return e>=L.digit0&&e<=L.digit9}function r6(e){return e>=L.digit0&&e<=L.digit9||e>=L.lowercaseA&&e<=L.lowercaseF||e>=L.uppercaseA&&e<=L.uppercaseF}function i6(e,t){let n=b3(t),r=new Set;for(let t=0;t<e.tokens.length;t++){let i=e.tokens[t];i.type!==I.name||i.isType||i.identifierRole!==G.Access&&i.identifierRole!==G.ObjectShorthand&&i.identifierRole!==G.ExportAccess||i.shadowsGlobal||r.add(e.identifierNameForToken(i)),i.type===I.jsxTagStart&&r.add(n.base),i.type===I.jsxTagStart&&t+1<e.tokens.length&&e.tokens[t+1].type===I.jsxTagEnd&&(r.add(n.base),r.add(n.fragmentBase)),i.type===I.jsxName&&i.identifierRole===G.Access&&(w3(e.identifierNameForToken(i))&&e.tokens[t+1].type!==I.dot||r.add(e.identifierNameForToken(i)))}return r}var a6=class e{__init(){this.nonTypeIdentifiers=new Set}__init2(){this.importInfoByPath=new Map}__init3(){this.importsToReplace=new Map}__init4(){this.identifierReplacements=new Map}__init5(){this.exportBindingsByLocalName=new Map}constructor(t,n,r,i,a,o,s){this.nameManager=t,this.tokens=n,this.enableLegacyTypeScriptModuleInterop=r,this.options=i,this.isTypeScriptTransformEnabled=a,this.keepUnusedImports=o,this.helperManager=s,e.prototype.__init.call(this),e.prototype.__init2.call(this),e.prototype.__init3.call(this),e.prototype.__init4.call(this),e.prototype.__init5.call(this)}preprocessTokens(){for(let e=0;e<this.tokens.tokens.length;e++)this.tokens.matches1AtIndex(e,I._import)&&!this.tokens.matches3AtIndex(e,I._import,I.name,I.eq)&&this.preprocessImportAtIndex(e),this.tokens.matches1AtIndex(e,I._export)&&!this.tokens.matches2AtIndex(e,I._export,I.eq)&&this.preprocessExportAtIndex(e);this.generateImportReplacements()}pruneTypeOnlyImports(){this.nonTypeIdentifiers=i6(this.tokens,this.options);for(let[e,t]of this.importInfoByPath.entries())t.hasBareImport||t.hasStarExport||t.exportStarNames.length>0||t.namedExports.length>0||[...t.defaultNames,...t.wildcardNames,...t.namedImports.map(({localName:e})=>e)].every(e=>this.shouldAutomaticallyElideImportedName(e))&&this.importsToReplace.set(e,``)}shouldAutomaticallyElideImportedName(e){return this.isTypeScriptTransformEnabled&&!this.keepUnusedImports&&!this.nonTypeIdentifiers.has(e)}generateImportReplacements(){for(let[e,t]of this.importInfoByPath.entries()){let{defaultNames:n,wildcardNames:r,namedImports:i,namedExports:a,exportStarNames:o,hasStarExport:s}=t;if(n.length===0&&r.length===0&&i.length===0&&a.length===0&&o.length===0&&!s){this.importsToReplace.set(e,`require('${e}');`);continue}let c=this.getFreeIdentifierForPath(e),l;l=this.enableLegacyTypeScriptModuleInterop?c:r.length>0?r[0]:this.getFreeIdentifierForPath(e);let u=`var ${c} = require('${e}');`;if(r.length>0)for(let e of r){let t=this.enableLegacyTypeScriptModuleInterop?c:`${this.helperManager.getHelperName(`interopRequireWildcard`)}(${c})`;u+=` var ${e} = ${t};`}else o.length>0&&l!==c?u+=` var ${l} = ${this.helperManager.getHelperName(`interopRequireWildcard`)}(${c});`:n.length>0&&l!==c&&(u+=` var ${l} = ${this.helperManager.getHelperName(`interopRequireDefault`)}(${c});`);for(let{importedName:e,localName:t}of a)u+=` ${this.helperManager.getHelperName(`createNamedExportFrom`)}(${c}, '${t}', '${e}');`;for(let e of o)u+=` exports.${e} = ${l};`;s&&(u+=` ${this.helperManager.getHelperName(`createStarExport`)}(${c});`),this.importsToReplace.set(e,u);for(let e of n)this.identifierReplacements.set(e,`${l}.default`);for(let{importedName:e,localName:t}of i)this.identifierReplacements.set(t,`${c}.${e}`)}}getFreeIdentifierForPath(e){let t=e.split(`/`),n=t[t.length-1].replace(/\W/g,``);return this.nameManager.claimFreeName(`_${n}`)}preprocessImportAtIndex(e){let t=[],n=[],r=[];if(e++,(this.tokens.matchesContextualAtIndex(e,F._type)||this.tokens.matches1AtIndex(e,I._typeof))&&!this.tokens.matches1AtIndex(e+1,I.comma)&&!this.tokens.matchesContextualAtIndex(e+1,F._from)||this.tokens.matches1AtIndex(e,I.parenL))return;if(this.tokens.matches1AtIndex(e,I.name)&&(t.push(this.tokens.identifierNameAtIndex(e)),e++,this.tokens.matches1AtIndex(e,I.comma)&&e++),this.tokens.matches1AtIndex(e,I.star)&&(e+=2,n.push(this.tokens.identifierNameAtIndex(e)),e++),this.tokens.matches1AtIndex(e,I.braceL)){let n=this.getNamedImports(e+1);e=n.newIndex;for(let e of n.namedImports)e.importedName==="default"?t.push(e.localName):r.push(e)}if(this.tokens.matchesContextualAtIndex(e,F._from)&&e++,!this.tokens.matches1AtIndex(e,I.string))throw Error(`Expected string token at the end of import statement.`);let i=this.tokens.stringValueAtIndex(e),a=this.getImportInfo(i);a.defaultNames.push(...t),a.wildcardNames.push(...n),a.namedImports.push(...r),t.length===0&&n.length===0&&r.length===0&&(a.hasBareImport=!0)}preprocessExportAtIndex(e){if(this.tokens.matches2AtIndex(e,I._export,I._var)||this.tokens.matches2AtIndex(e,I._export,I._let)||this.tokens.matches2AtIndex(e,I._export,I._const))this.preprocessVarExportAtIndex(e);else if(this.tokens.matches2AtIndex(e,I._export,I._function)||this.tokens.matches2AtIndex(e,I._export,I._class)){let t=this.tokens.identifierNameAtIndex(e+2);this.addExportBinding(t,t)}else if(this.tokens.matches3AtIndex(e,I._export,I.name,I._function)){let t=this.tokens.identifierNameAtIndex(e+3);this.addExportBinding(t,t)}else this.tokens.matches2AtIndex(e,I._export,I.braceL)?this.preprocessNamedExportAtIndex(e):this.tokens.matches2AtIndex(e,I._export,I.star)&&this.preprocessExportStarAtIndex(e)}preprocessVarExportAtIndex(e){let t=0;for(let n=e+2;;n++)if(this.tokens.matches1AtIndex(n,I.braceL)||this.tokens.matches1AtIndex(n,I.dollarBraceL)||this.tokens.matches1AtIndex(n,I.bracketL))t++;else if(this.tokens.matches1AtIndex(n,I.braceR)||this.tokens.matches1AtIndex(n,I.bracketR))t--;else if(t===0&&!this.tokens.matches1AtIndex(n,I.name))break;else if(this.tokens.matches1AtIndex(1,I.eq)){let e=this.tokens.currentToken().rhsEndIndex;if(e==null)throw Error(`Expected = token with an end index.`);n=e-1}else if(a4(this.tokens.tokens[n])){let e=this.tokens.identifierNameAtIndex(n);this.identifierReplacements.set(e,`exports.${e}`)}}preprocessNamedExportAtIndex(e){e+=2;let{newIndex:t,namedImports:n}=this.getNamedImports(e);if(e=t,this.tokens.matchesContextualAtIndex(e,F._from))e++;else{for(let{importedName:e,localName:t}of n)this.addExportBinding(e,t);return}if(!this.tokens.matches1AtIndex(e,I.string))throw Error(`Expected string token at the end of import statement.`);let r=this.tokens.stringValueAtIndex(e);this.getImportInfo(r).namedExports.push(...n)}preprocessExportStarAtIndex(e){let t=null;if(this.tokens.matches3AtIndex(e,I._export,I.star,I._as)?(e+=3,t=this.tokens.identifierNameAtIndex(e),e+=2):e+=3,!this.tokens.matches1AtIndex(e,I.string))throw Error(`Expected string token at the end of star export statement.`);let n=this.tokens.stringValueAtIndex(e),r=this.getImportInfo(n);t===null?r.hasStarExport=!0:r.exportStarNames.push(t)}getNamedImports(e){let t=[];for(;;){if(this.tokens.matches1AtIndex(e,I.braceR)){e++;break}let n=_3(this.tokens,e);if(e=n.endIndex,n.isType||t.push({importedName:n.leftName,localName:n.rightName}),this.tokens.matches2AtIndex(e,I.comma,I.braceR)){e+=2;break}if(this.tokens.matches1AtIndex(e,I.braceR)){e++;break}if(this.tokens.matches1AtIndex(e,I.comma))e++;else throw Error(`Unexpected token: ${JSON.stringify(this.tokens.tokens[e])}`)}return{newIndex:e,namedImports:t}}getImportInfo(e){let t=this.importInfoByPath.get(e);if(t)return t;let n={defaultNames:[],wildcardNames:[],namedImports:[],namedExports:[],hasBareImport:!1,exportStarNames:[],hasStarExport:!1};return this.importInfoByPath.set(e,n),n}addExportBinding(e,t){this.exportBindingsByLocalName.has(e)||this.exportBindingsByLocalName.set(e,[]),this.exportBindingsByLocalName.get(e).push(t)}claimImportCode(e){let t=this.importsToReplace.get(e);return this.importsToReplace.set(e,``),t||``}getIdentifierReplacement(e){return this.identifierReplacements.get(e)||null}resolveExportBinding(e){let t=this.exportBindingsByLocalName.get(e);return!t||t.length===0?null:t.map(e=>`exports.${e}`).join(` = `)}getGlobalNames(){return new Set([...this.identifierReplacements.keys(),...this.exportBindingsByLocalName.keys()])}},o6=44,s6=59,c6=`ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/`,l6=new Uint8Array(64),u6=new Uint8Array(128);for(let e=0;e<c6.length;e++){let t=c6.charCodeAt(e);l6[e]=t,u6[t]=e}function d6(e,t,n){let r=t-n;r=r<0?-r<<1|1:r<<1;do{let t=r&31;(r>>>=5)>0&&(t|=32),e.write(l6[t])}while(r>0);return t}var f6=16384,p6=typeof TextDecoder<`u`?new TextDecoder:typeof Buffer<`u`?{decode(e){return Buffer.from(e.buffer,e.byteOffset,e.byteLength).toString()}}:{decode(e){let t=``;for(let n=0;n<e.length;n++)t+=String.fromCharCode(e[n]);return t}},m6=class{constructor(){this.pos=0,this.out=``,this.buffer=new Uint8Array(f6)}write(e){let{buffer:t}=this;t[this.pos++]=e,this.pos===f6&&(this.out+=p6.decode(t),this.pos=0)}flush(){let{buffer:e,out:t,pos:n}=this;return n>0?t+p6.decode(e.subarray(0,n)):t}};function h6(e){let t=new m6,n=0,r=0,i=0,a=0;for(let o=0;o<e.length;o++){let s=e[o];if(o>0&&t.write(s6),s.length===0)continue;let c=0;for(let e=0;e<s.length;e++){let o=s[e];e>0&&t.write(o6),c=d6(t,o[0],c),o.length!==1&&(n=d6(t,o[1],n),r=d6(t,o[2],r),i=d6(t,o[3],i),o.length!==4&&(a=d6(t,o[4],a)))}}return t.flush()}var g6=`ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/`,_6=new Uint8Array(64),v6=new Uint8Array(128);for(let e=0;e<g6.length;e++){let t=g6.charCodeAt(e);_6[e]=t,v6[t]=e}t(((e,t,n)=>{var r;(function(n,i){typeof e==`object`&&t!==void 0?t.exports=i():typeof r==`function`&&r.amd?r(i):(n=typeof globalThis<`u`?globalThis:n||self,n.resolveURI=i())})(n,(function(){let e=/^[\w+.-]+:\/\//,t=/^([\w+.-]+:)\/\/([^@/#?]*@)?([^:/#?]*)(:\d+)?(\/[^#?]*)?(\?[^#]*)?(#.*)?/,n=/^file:(?:\/\/((?![a-z]:)[^/#?]*)?)?(\/?[^#?]*)(\?[^#]*)?(#.*)?/i;function r(e){return e.startsWith(`/`)}function i(e){return/^[.?#]/.test(e)}function a(e){let n=t.exec(e);return o(n[1],n[2]||``,n[3],n[4]||``,n[5]||`/`,n[6]||``,n[7]||``)}function o(e,t,n,r,i,a,o){return{scheme:e,user:t,host:n,port:r,path:i,query:a,hash:o,type:7}}function s(t){if(t.startsWith(`//`)){let e=a(`http:`+t);return e.scheme=``,e.type=6,e}if(r(t)){let e=a(`http://foo.com`+t);return e.scheme=``,e.host=``,e.type=5,e}if(t.startsWith(`file:`))return function(e){let t=n.exec(e),i=t[2];return o(`file:`,``,t[1]||``,``,r(i)?i:`/`+i,t[3]||``,t[4]||``)}(t);if(function(t){return e.test(t)}(t))return a(t);let i=a(`http://foo.com/`+t);return i.scheme=``,i.host=``,i.type=t?t.startsWith(`?`)?3:t.startsWith(`#`)?2:4:1,i}function c(e){if(e.endsWith(`/..`))return e;let t=e.lastIndexOf(`/`);return e.slice(0,t+1)}function l(e,t){u(t,t.type),e.path=e.path===`/`?t.path:c(t.path)+e.path}function u(e,t){let n=t<=4,r=e.path.split(`/`),i=1,a=0,o=!1;for(let e=1;e<r.length;e++){let t=r[e];t?(o=!1,t!==`.`&&(t===`..`?a?(o=!0,a--,i--):n&&(r[i++]=t):(r[i++]=t,a++))):o=!0}let s=``;for(let e=1;e<i;e++)s+=`/`+r[e];(!s||o&&!s.endsWith(`/..`))&&(s+=`/`),e.path=s}return function(e,t){if(!e&&!t)return``;let n=s(e),r=n.type;if(t&&r!==7){let e=s(t),i=e.type;switch(r){case 1:n.hash=e.hash;case 2:n.query=e.query;case 3:case 4:l(n,e);case 5:n.user=e.user,n.host=e.host,n.port=e.port;case 6:n.scheme=e.scheme}i>r&&(r=i)}u(n,r);let a=n.query+n.hash;switch(r){case 2:case 3:return a;case 4:{let r=n.path.slice(1);return r?i(t||e)&&!i(r)?`./`+r+a:r+a:a||`.`}case 5:return n.path+a;default:return n.scheme+`//`+n.user+n.host+n.port+n.path+a}}}))}))();var y6=class{constructor(){this._indexes={__proto__:null},this.array=[]}};function b6(e){return e}function x6(e,t){let n=function(e,t){return b6(e)._indexes[t]}(e,t);if(n!==void 0)return n;let{array:r,_indexes:i}=b6(e);return i[t]=r.push(t)-1}var S6=0,C6=1,w6=2,T6=3,E6=4,eb=-1,tb=class{constructor({file:e,sourceRoot:t}={}){this._names=new y6,this._sources=new y6,this._sourcesContent=[],this._mappings=[],this.file=e,this.sourceRoot=t,this._ignoreList=new y6}};function nb(e){return e}var rb=(e,t,n,r,i,a,o,s)=>ab(!0,e,t,n,r,i,a,o,s);function ib(e){let t=function(e){let{_mappings:t,_sources:n,_sourcesContent:r,_names:i,_ignoreList:a}=nb(e);return cb(t),{version:3,file:e.file||void 0,names:i.array,sourceRoot:e.sourceRoot||void 0,sources:n.array,sourcesContent:r,mappings:t,ignoreList:a.array}}(e);return Object.assign({},t,{mappings:h6(t.mappings)})}function ab(e,t,n,r,i,a,o,s,c){let{_mappings:l,_sources:u,_sourcesContent:d,_names:f}=nb(t),p=function(e,t){for(let n=e.length;n<=t;n++)e[n]=[];return e[t]}(l,n),m=ob(p,r);if(!i)return e&&function(e,t){return t===0||e[t-1].length===1}(p,m)?void 0:sb(p,m,[r]);let h=x6(u,i),g=s?x6(f,s):eb;if(h===d.length&&(d[h]=c??null),!(e&&lb(p,m,h,a,o,g)))return sb(p,m,s?[r,h,a,o,g]:[r,h,a,o])}function ob(e,t){let n=e.length;for(let r=n-1;r>=0&&!(t>=e[r][S6]);n=r--);return n}function sb(e,t,n){for(let n=e.length;n>t;n--)e[n]=e[n-1];e[t]=n}function cb(e){let{length:t}=e,n=t;for(let t=n-1;t>=0&&!(e[t].length>0);n=t,t--);n<t&&(e.length=n)}function lb(e,t,n,r,i,a){if(t===0)return!1;let o=e[t-1];return o.length!==1&&n===o[C6]&&r===o[w6]&&i===o[T6]&&a===(o.length===5?o[E6]:eb)}function ub({code:e,mappings:t},n,r,i,a){let o=db(i,a),s=new tb({file:r.compiledFilename}),c=0,l=t[0];for(;l===void 0&&c<t.length-1;)c++,l=t[c];let u=0,d=0;l!==d&&rb(s,u,0,n,u,0);for(let r=0;r<e.length;r++){if(r===l){let e=l-d,i=o[c];for(rb(s,u,e,n,u,i);(l===r||l===void 0)&&c<t.length-1;)c++,l=t[c]}e.charCodeAt(r)===L.lineFeed&&(u++,d=r+1,l!==d&&rb(s,u,0,n,u,0))}let{sourceRoot:f,sourcesContent:p,...m}=ib(s);return m}function db(e,t){let n=Array(t.length),r=0,i=t[r].start,a=0;for(let o=0;o<e.length;o++)o===i&&(n[r]=i-a,r++,i=t[r].start),e.charCodeAt(o)===L.lineFeed&&(a=o+1);return n}var fb={require:`
    import {createRequire as CREATE_REQUIRE_NAME} from "module";
    const require = CREATE_REQUIRE_NAME(import.meta.url);
  `,interopRequireWildcard:`
    function interopRequireWildcard(obj) {
      if (obj && obj.__esModule) {
        return obj;
      } else {
        var newObj = {};
        if (obj != null) {
          for (var key in obj) {
            if (Object.prototype.hasOwnProperty.call(obj, key)) {
              newObj[key] = obj[key];
            }
          }
        }
        newObj.default = obj;
        return newObj;
      }
    }
  `,interopRequireDefault:`
    function interopRequireDefault(obj) {
      return obj && obj.__esModule ? obj : { default: obj };
    }
  `,createNamedExportFrom:`
    function createNamedExportFrom(obj, localName, importedName) {
      Object.defineProperty(exports, localName, {enumerable: true, configurable: true, get: () => obj[importedName]});
    }
  `,createStarExport:`
    function createStarExport(obj) {
      Object.keys(obj)
        .filter((key) => key !== "default" && key !== "__esModule")
        .forEach((key) => {
          if (exports.hasOwnProperty(key)) {
            return;
          }
          Object.defineProperty(exports, key, {enumerable: true, configurable: true, get: () => obj[key]});
        });
    }
  `,nullishCoalesce:`
    function nullishCoalesce(lhs, rhsFn) {
      if (lhs != null) {
        return lhs;
      } else {
        return rhsFn();
      }
    }
  `,asyncNullishCoalesce:`
    async function asyncNullishCoalesce(lhs, rhsFn) {
      if (lhs != null) {
        return lhs;
      } else {
        return await rhsFn();
      }
    }
  `,optionalChain:`
    function optionalChain(ops) {
      let lastAccessLHS = undefined;
      let value = ops[0];
      let i = 1;
      while (i < ops.length) {
        const op = ops[i];
        const fn = ops[i + 1];
        i += 2;
        if ((op === 'optionalAccess' || op === 'optionalCall') && value == null) {
          return undefined;
        }
        if (op === 'access' || op === 'optionalAccess') {
          lastAccessLHS = value;
          value = fn(value);
        } else if (op === 'call' || op === 'optionalCall') {
          value = fn((...args) => value.call(lastAccessLHS, ...args));
          lastAccessLHS = undefined;
        }
      }
      return value;
    }
  `,asyncOptionalChain:`
    async function asyncOptionalChain(ops) {
      let lastAccessLHS = undefined;
      let value = ops[0];
      let i = 1;
      while (i < ops.length) {
        const op = ops[i];
        const fn = ops[i + 1];
        i += 2;
        if ((op === 'optionalAccess' || op === 'optionalCall') && value == null) {
          return undefined;
        }
        if (op === 'access' || op === 'optionalAccess') {
          lastAccessLHS = value;
          value = await fn(value);
        } else if (op === 'call' || op === 'optionalCall') {
          value = await fn((...args) => value.call(lastAccessLHS, ...args));
          lastAccessLHS = undefined;
        }
      }
      return value;
    }
  `,optionalChainDelete:`
    function optionalChainDelete(ops) {
      const result = OPTIONAL_CHAIN_NAME(ops);
      return result == null ? true : result;
    }
  `,asyncOptionalChainDelete:`
    async function asyncOptionalChainDelete(ops) {
      const result = await ASYNC_OPTIONAL_CHAIN_NAME(ops);
      return result == null ? true : result;
    }
  `},pb=class e{__init(){this.helperNames={}}__init2(){this.createRequireName=null}constructor(t){this.nameManager=t,e.prototype.__init.call(this),e.prototype.__init2.call(this)}getHelperName(e){let t=this.helperNames[e];return t||(t=this.nameManager.claimFreeName(`_${e}`),this.helperNames[e]=t,t)}emitHelpers(){let e=``;this.helperNames.optionalChainDelete&&this.getHelperName(`optionalChain`),this.helperNames.asyncOptionalChainDelete&&this.getHelperName(`asyncOptionalChain`);for(let[t,n]of Object.entries(fb)){let r=this.helperNames[t],i=n;t===`optionalChainDelete`?i=i.replace(`OPTIONAL_CHAIN_NAME`,this.helperNames.optionalChain):t===`asyncOptionalChainDelete`?i=i.replace(`ASYNC_OPTIONAL_CHAIN_NAME`,this.helperNames.asyncOptionalChain):t===`require`&&(this.createRequireName===null&&(this.createRequireName=this.nameManager.claimFreeName(`_createRequire`)),i=i.replace(/CREATE_REQUIRE_NAME/g,this.createRequireName)),r&&(e+=` `,e+=i.replace(t,r).replace(/\s+/g,` `).trim())}return e}};function mb(e,t,n){hb(e,n)&&gb(e,t,n)}function hb(e,t){for(let n of e.tokens)if(n.type===I.name&&!n.isType&&o4(n)&&t.has(e.identifierNameForToken(n)))return!0;return!1}function gb(e,t,n){let r=[],i=t.length-1;for(let a=e.tokens.length-1;;a--){for(;r.length>0&&r[r.length-1].startTokenIndex===a+1;)r.pop();for(;i>=0&&t[i].endTokenIndex===a+1;)r.push(t[i]),i--;if(a<0)break;let o=e.tokens[a],s=e.identifierNameForToken(o);if(r.length>1&&!o.isType&&o.type===I.name&&n.has(s)){if(c4(o))_b(r[r.length-1],e,s);else if(l4(o)){let t=r.length-1;for(;t>0&&!r[t].isFunctionScope;)t--;if(t<0)throw Error(`Did not find parent function scope.`);_b(r[t],e,s)}}}if(r.length>0)throw Error(`Expected empty scope stack after processing file.`)}function _b(e,t,n){for(let r=e.startTokenIndex;r<e.endTokenIndex;r++){let e=t.tokens[r];(e.type===I.name||e.type===I.jsxName)&&t.identifierNameForToken(e)===n&&(e.shadowsGlobal=!0)}}function vb(e,t){let n=[];for(let r of t)r.type===I.name&&n.push(e.slice(r.start,r.end));return n}var yb=class e{__init(){this.usedNames=new Set}constructor(t,n){e.prototype.__init.call(this),this.usedNames=new Set(vb(t,n))}claimFreeName(e){let t=this.findFreeName(e);return this.usedNames.add(t),t}findFreeName(e){if(!this.usedNames.has(e))return e;let t=2;for(;this.usedNames.has(e+String(t));)t++;return e+String(t)}},bb=t(((e,t,n)=>{var r=n&&n.__extends||(function(){var e=function(t,n){return e=Object.setPrototypeOf||{__proto__:[]}instanceof Array&&function(e,t){e.__proto__=t}||function(e,t){for(var n in t)t.hasOwnProperty(n)&&(e[n]=t[n])},e(t,n)};return function(t,n){e(t,n);function r(){this.constructor=t}t.prototype=n===null?Object.create(n):(r.prototype=n.prototype,new r)}})();Object.defineProperty(e,"__esModule",{value:!0}),e.DetailContext=e.NoopContext=e.VError=void 0;var i=function(e){r(t,e);function t(n,r){var i=e.call(this,r)||this;return i.path=n,Object.setPrototypeOf(i,t.prototype),i}return t}(Error);e.VError=i,e.NoopContext=function(){function e(){}return e.prototype.fail=function(e,t,n){return!1},e.prototype.unionResolver=function(){return this},e.prototype.createContext=function(){return this},e.prototype.resolveUnion=function(e){},e}();var a=function(){function e(){this._propNames=[``],this._messages=[null],this._score=0}return e.prototype.fail=function(e,t,n){return this._propNames.push(e),this._messages.push(t),this._score+=n,!1},e.prototype.unionResolver=function(){return new o},e.prototype.resolveUnion=function(e){for(var t,n,r=e,i=null,a=0,o=r.contexts;a<o.length;a++){var s=o[a];(!i||s._score>=i._score)&&(i=s)}i&&i._score>0&&((t=this._propNames).push.apply(t,i._propNames),(n=this._messages).push.apply(n,i._messages))},e.prototype.getError=function(e){for(var t=[],n=this._propNames.length-1;n>=0;n--){var r=this._propNames[n];e+=typeof r==`number`?`[`+r+`]`:r?`.`+r:``;var a=this._messages[n];a&&t.push(e+` `+a)}return new i(e,t.join(`; `))},e.prototype.getErrorDetail=function(e){for(var t=[],n=this._propNames.length-1;n>=0;n--){var r=this._propNames[n];e+=typeof r==`number`?`[`+r+`]`:r?`.`+r:``;var i=this._messages[n];i&&t.push({path:e,message:i})}for(var a=null,n=t.length-1;n>=0;n--)a&&(t[n].nested=[a]),a=t[n];return a},e}();e.DetailContext=a;var o=function(){function e(){this.contexts=[]}return e.prototype.createContext=function(){var e=new a;return this.contexts.push(e),e},e}()})),xb=t(((e,t,n)=>{var r=n&&n.__extends||(function(){var e=function(t,n){return e=Object.setPrototypeOf||{__proto__:[]}instanceof Array&&function(e,t){e.__proto__=t}||function(e,t){for(var n in t)t.hasOwnProperty(n)&&(e[n]=t[n])},e(t,n)};return function(t,n){e(t,n);function r(){this.constructor=t}t.prototype=n===null?Object.create(n):(r.prototype=n.prototype,new r)}})();Object.defineProperty(e,"__esModule",{value:!0}),e.basicTypes=e.BasicType=e.TParamList=e.TParam=e.param=e.TFunc=e.func=e.TProp=e.TOptional=e.opt=e.TIface=e.iface=e.TEnumLiteral=e.enumlit=e.TEnumType=e.enumtype=e.TIntersection=e.intersection=e.TUnion=e.union=e.TTuple=e.tuple=e.TArray=e.array=e.TLiteral=e.lit=e.TName=e.name=e.TType=void 0;var i=bb(),a=function(){};e.TType=a;function o(e){return typeof e==`string`?c(e):e}function s(e,t){var n=e[t];if(!n)throw Error(`Unknown type `+t);return n}function c(e){return new l(e)}e.name=c;var l=function(e){r(t,e);function t(t){var n=e.call(this)||this;return n.name=t,n._failMsg=`is not a `+t,n}return t.prototype.getChecker=function(e,n,r){var i=this,a=s(e,this.name),o=a.getChecker(e,n,r);return a instanceof v||a instanceof t?o:function(e,t){return o(e,t)?!0:t.fail(null,i._failMsg,0)}},t}(a);e.TName=l,e.lit=function(e){return new u(e)};var u=function(e){r(t,e);function t(t){var n=e.call(this)||this;return n.value=t,n.name=JSON.stringify(t),n._failMsg=`is not `+n.name,n}return t.prototype.getChecker=function(e,t){var n=this;return function(e,t){return e===n.value||t.fail(null,n._failMsg,-1)}},t}(a);e.TLiteral=u,e.array=function(e){return new d(o(e))};var d=function(e){r(t,e);function t(t){var n=e.call(this)||this;return n.ttype=t,n}return t.prototype.getChecker=function(e,t){var n=this.ttype.getChecker(e,t);return function(e,t){if(!Array.isArray(e))return t.fail(null,`is not an array`,0);for(var r=0;r<e.length;r++)if(!n(e[r],t))return t.fail(r,null,1);return!0}},t}(a);e.TArray=d,e.tuple=function(){return new f([...arguments].map(function(e){return o(e)}))};var f=function(e){r(t,e);function t(t){var n=e.call(this)||this;return n.ttypes=t,n}return t.prototype.getChecker=function(e,t){var n=this.ttypes.map(function(n){return n.getChecker(e,t)}),r=function(e,t){if(!Array.isArray(e))return t.fail(null,`is not an array`,0);for(var r=0;r<n.length;r++)if(!n[r](e[r],t))return t.fail(r,null,1);return!0};return t?function(e,t){return r(e,t)?e.length<=n.length||t.fail(n.length,`is extraneous`,2):!1}:r},t}(a);e.TTuple=f,e.union=function(){return new p([...arguments].map(function(e){return o(e)}))};var p=function(e){r(t,e);function t(t){var n=e.call(this)||this;n.ttypes=t;var r=t.map(function(e){return e instanceof l||e instanceof u?e.name:null}).filter(function(e){return e}),i=t.length-r.length;return r.length?(i>0&&r.push(i+` more`),n._failMsg=`is none of `+r.join(`, `)):n._failMsg=`is none of `+i+` types`,n}return t.prototype.getChecker=function(e,t){var n=this,r=this.ttypes.map(function(n){return n.getChecker(e,t)});return function(e,t){for(var i=t.unionResolver(),a=0;a<r.length;a++)if(r[a](e,i.createContext()))return!0;return t.resolveUnion(i),t.fail(null,n._failMsg,0)}},t}(a);e.TUnion=p,e.intersection=function(){return new m([...arguments].map(function(e){return o(e)}))};var m=function(e){r(t,e);function t(t){var n=e.call(this)||this;return n.ttypes=t,n}return t.prototype.getChecker=function(e,t){var n=new Set,r=this.ttypes.map(function(r){return r.getChecker(e,t,n)});return function(e,t){return r.every(function(n){return n(e,t)})?!0:t.fail(null,null,0)}},t}(a);e.TIntersection=m,e.enumtype=function(e){return new h(e)};var h=function(e){r(t,e);function t(t){var n=e.call(this)||this;return n.members=t,n.validValues=new Set,n._failMsg=`is not a valid enum value`,n.validValues=new Set(Object.keys(t).map(function(e){return t[e]})),n}return t.prototype.getChecker=function(e,t){var n=this;return function(e,t){return n.validValues.has(e)?!0:t.fail(null,n._failMsg,0)}},t}(a);e.TEnumType=h,e.enumlit=function(e,t){return new g(e,t)};var g=function(e){r(t,e);function t(t,n){var r=e.call(this)||this;return r.enumName=t,r.prop=n,r._failMsg=`is not `+t+`.`+n,r}return t.prototype.getChecker=function(e,t){var n=this,r=s(e,this.enumName);if(!(r instanceof h))throw Error(`Type `+this.enumName+` used in enumlit is not an enum type`);var i=r.members[this.prop];if(!r.members.hasOwnProperty(this.prop))throw Error(`Unknown value `+this.enumName+`.`+this.prop+` used in enumlit`);return function(e,t){return e===i||t.fail(null,n._failMsg,-1)}},t}(a);e.TEnumLiteral=g,e.iface=function(e,t){return new ee(e,function(e){return Object.keys(e).map(function(t){return function(e,t){return t instanceof te?new ne(e,t.ttype,!0):new ne(e,o(t),!1)}(t,e[t])})}(t))};var ee=function(e){r(t,e);function t(t,n){var r=e.call(this)||this;return r.bases=t,r.props=n,r.propSet=new Set(n.map(function(e){return e.name})),r}return t.prototype.getChecker=function(e,t,n){var r=this,a=this.bases.map(function(n){return s(e,n).getChecker(e,t)}),o=this.props.map(function(n){return n.ttype.getChecker(e,t)}),c=new i.NoopContext,l=this.props.map(function(e,t){return!e.isOpt&&!o[t](void 0,c)}),u=function(e,t){if(typeof e!=`object`||!e)return t.fail(null,`is not an object`,0);for(var n=0;n<a.length;n++)if(!a[n](e,t))return!1;for(var n=0;n<o.length;n++){var i=r.props[n].name,s=e[i];if(s===void 0){if(l[n])return t.fail(i,`is missing`,1)}else if(!o[n](s,t))return t.fail(i,null,1)}return!0};if(!t)return u;var d=this.propSet;return n&&(this.propSet.forEach(function(e){return n.add(e)}),d=n),function(e,t){if(!u(e,t))return!1;for(var n in e)if(!d.has(n))return t.fail(n,`is extraneous`,2);return!0}},t}(a);e.TIface=ee,e.opt=function(e){return new te(o(e))};var te=function(e){r(t,e);function t(t){var n=e.call(this)||this;return n.ttype=t,n}return t.prototype.getChecker=function(e,t){var n=this.ttype.getChecker(e,t);return function(e,t){return e===void 0||n(e,t)}},t}(a);e.TOptional=te;var ne=function(e,t,n){this.name=e,this.ttype=t,this.isOpt=n};e.TProp=ne,e.func=function(e){return new re(new ie([...arguments].slice(1)),o(e))};var re=function(e){r(t,e);function t(t,n){var r=e.call(this)||this;return r.paramList=t,r.result=n,r}return t.prototype.getChecker=function(e,t){return function(e,t){return typeof e==`function`||t.fail(null,`is not a function`,0)}},t}(a);e.TFunc=re,e.param=function(e,t,n){return new _(e,o(t),!!n)};var _=function(e,t,n){this.name=e,this.ttype=t,this.isOpt=n};e.TParam=_;var ie=function(e){r(t,e);function t(t){var n=e.call(this)||this;return n.params=t,n}return t.prototype.getChecker=function(e,t){var n=this,r=this.params.map(function(n){return n.ttype.getChecker(e,t)}),a=new i.NoopContext,o=this.params.map(function(e,t){return!e.isOpt&&!r[t](void 0,a)}),s=function(e,t){if(!Array.isArray(e))return t.fail(null,`is not an array`,0);for(var i=0;i<r.length;i++){var a=n.params[i];if(e[i]===void 0){if(o[i])return t.fail(a.name,`is missing`,1)}else if(!r[i](e[i],t))return t.fail(a.name,null,1)}return!0};return t?function(e,t){return s(e,t)?e.length<=r.length||t.fail(r.length,`is extraneous`,2):!1}:s},t}(a);e.TParamList=ie;var v=function(e){r(t,e);function t(t,n){var r=e.call(this)||this;return r.validator=t,r.message=n,r}return t.prototype.getChecker=function(e,t){var n=this;return function(e,t){return n.validator(e)?!0:t.fail(null,n.message,0)}},t}(a);e.BasicType=v,e.basicTypes={any:new v(function(e){return!0},`is invalid`),number:new v(function(e){return typeof e==`number`},`is not a number`),object:new v(function(e){return typeof e==`object`&&e},`is not an object`),boolean:new v(function(e){return typeof e==`boolean`},`is not a boolean`),string:new v(function(e){return typeof e==`string`},`is not a string`),symbol:new v(function(e){return typeof e==`symbol`},`is not a symbol`),void:new v(function(e){return e==null},`is not void`),undefined:new v(function(e){return e===void 0},`is not undefined`),null:new v(function(e){return e===null},`is not null`),never:new v(function(e){return!1},`is unexpected`),Date:new v(oe(`[object Date]`),`is not a Date`),RegExp:new v(oe(`[object RegExp]`),`is not a RegExp`)};var ae=Object.prototype.toString;function oe(e){return function(t){return typeof t==`object`&&t&&ae.call(t)===e}}typeof Buffer<`u`&&(e.basicTypes.Buffer=new v(function(e){return Buffer.isBuffer(e)},`is not a Buffer`));for(var se=function(t){e.basicTypes[t.name]=new v(function(e){return e instanceof t},`is not a `+t.name)},ce=0,le=[Int8Array,Uint8Array,Uint8ClampedArray,Int16Array,Uint16Array,Int32Array,Uint32Array,Float32Array,Float64Array,ArrayBuffer];ce<le.length;ce++)se(le[ce])})),Sb=e(t(((e,t,n)=>{var r=n&&n.__spreadArrays||function(){for(var e=0,t=0,n=arguments.length;t<n;t++)e+=arguments[t].length;for(var r=Array(e),i=0,t=0;t<n;t++)for(var a=arguments[t],o=0,s=a.length;o<s;o++,i++)r[i]=a[o];return r};Object.defineProperty(e,"__esModule",{value:!0}),e.Checker=e.createCheckers=void 0;var i=xb(),a=bb(),o=xb();Object.defineProperty(e,"TArray",{enumerable:!0,get:function(){return o.TArray}}),Object.defineProperty(e,"TEnumType",{enumerable:!0,get:function(){return o.TEnumType}}),Object.defineProperty(e,"TEnumLiteral",{enumerable:!0,get:function(){return o.TEnumLiteral}}),Object.defineProperty(e,"TFunc",{enumerable:!0,get:function(){return o.TFunc}}),Object.defineProperty(e,"TIface",{enumerable:!0,get:function(){return o.TIface}}),Object.defineProperty(e,"TLiteral",{enumerable:!0,get:function(){return o.TLiteral}}),Object.defineProperty(e,"TName",{enumerable:!0,get:function(){return o.TName}}),Object.defineProperty(e,"TOptional",{enumerable:!0,get:function(){return o.TOptional}}),Object.defineProperty(e,"TParam",{enumerable:!0,get:function(){return o.TParam}}),Object.defineProperty(e,"TParamList",{enumerable:!0,get:function(){return o.TParamList}}),Object.defineProperty(e,"TProp",{enumerable:!0,get:function(){return o.TProp}}),Object.defineProperty(e,"TTuple",{enumerable:!0,get:function(){return o.TTuple}}),Object.defineProperty(e,"TType",{enumerable:!0,get:function(){return o.TType}}),Object.defineProperty(e,"TUnion",{enumerable:!0,get:function(){return o.TUnion}}),Object.defineProperty(e,"TIntersection",{enumerable:!0,get:function(){return o.TIntersection}}),Object.defineProperty(e,"array",{enumerable:!0,get:function(){return o.array}}),Object.defineProperty(e,"enumlit",{enumerable:!0,get:function(){return o.enumlit}}),Object.defineProperty(e,"enumtype",{enumerable:!0,get:function(){return o.enumtype}}),Object.defineProperty(e,"func",{enumerable:!0,get:function(){return o.func}}),Object.defineProperty(e,"iface",{enumerable:!0,get:function(){return o.iface}}),Object.defineProperty(e,"lit",{enumerable:!0,get:function(){return o.lit}}),Object.defineProperty(e,"name",{enumerable:!0,get:function(){return o.name}}),Object.defineProperty(e,"opt",{enumerable:!0,get:function(){return o.opt}}),Object.defineProperty(e,"param",{enumerable:!0,get:function(){return o.param}}),Object.defineProperty(e,"tuple",{enumerable:!0,get:function(){return o.tuple}}),Object.defineProperty(e,"union",{enumerable:!0,get:function(){return o.union}}),Object.defineProperty(e,"intersection",{enumerable:!0,get:function(){return o.intersection}}),Object.defineProperty(e,"BasicType",{enumerable:!0,get:function(){return o.BasicType}});var s=bb();Object.defineProperty(e,"VError",{enumerable:!0,get:function(){return s.VError}}),e.createCheckers=function(){for(var e=[...arguments],t=Object.assign.apply(Object,r([{},i.basicTypes],e)),n={},a=0,o=e;a<o.length;a++)for(var s=o[a],l=0,u=Object.keys(s);l<u.length;l++){var d=u[l];n[d]=new c(t,s[d])}return n};var c=function(){function e(e,t,n){if(n===void 0&&(n=`value`),this.suite=e,this.ttype=t,this._path=n,this.props=new Map,t instanceof i.TIface)for(var r=0,a=t.props;r<a.length;r++){var o=a[r];this.props.set(o.name,o.ttype)}this.checkerPlain=this.ttype.getChecker(e,!1),this.checkerStrict=this.ttype.getChecker(e,!0)}return e.prototype.setReportedPath=function(e){this._path=e},e.prototype.check=function(e){return this._doCheck(this.checkerPlain,e)},e.prototype.test=function(e){return this.checkerPlain(e,new a.NoopContext)},e.prototype.validate=function(e){return this._doValidate(this.checkerPlain,e)},e.prototype.strictCheck=function(e){return this._doCheck(this.checkerStrict,e)},e.prototype.strictTest=function(e){return this.checkerStrict(e,new a.NoopContext)},e.prototype.strictValidate=function(e){return this._doValidate(this.checkerStrict,e)},e.prototype.getProp=function(t){var n=this.props.get(t);if(!n)throw Error(`Type has no property `+t);return new e(this.suite,n,this._path+`.`+t)},e.prototype.methodArgs=function(t){var n=this._getMethod(t);return new e(this.suite,n.paramList)},e.prototype.methodResult=function(t){var n=this._getMethod(t);return new e(this.suite,n.result)},e.prototype.getArgs=function(){if(!(this.ttype instanceof i.TFunc))throw Error(`getArgs() applied to non-function`);return new e(this.suite,this.ttype.paramList)},e.prototype.getResult=function(){if(!(this.ttype instanceof i.TFunc))throw Error(`getResult() applied to non-function`);return new e(this.suite,this.ttype.result)},e.prototype.getType=function(){return this.ttype},e.prototype._doCheck=function(e,t){if(!e(t,new a.NoopContext)){var n=new a.DetailContext;throw e(t,n),n.getError(this._path)}},e.prototype._doValidate=function(e,t){if(e(t,new a.NoopContext))return null;var n=new a.DetailContext;return e(t,n),n.getErrorDetail(this._path)},e.prototype._getMethod=function(e){var t=this.props.get(e);if(!t)throw Error(`Type has no property `+e);if(!(t instanceof i.TFunc))throw Error(`Property `+e+` is not a method`);return t},e}();e.Checker=c}))()),Cb={Transform:Sb.union(Sb.lit(`jsx`),Sb.lit(`typescript`),Sb.lit(`flow`),Sb.lit(`imports`),Sb.lit(`react-hot-loader`),Sb.lit(`jest`)),SourceMapOptions:Sb.iface([],{compiledFilename:`string`}),Options:Sb.iface([],{transforms:Sb.array(`Transform`),disableESTransforms:Sb.opt(`boolean`),jsxRuntime:Sb.opt(Sb.union(Sb.lit(`classic`),Sb.lit(`automatic`),Sb.lit(`preserve`))),production:Sb.opt(`boolean`),jsxImportSource:Sb.opt(`string`),jsxPragma:Sb.opt(`string`),jsxFragmentPragma:Sb.opt(`string`),keepUnusedImports:Sb.opt(`boolean`),preserveDynamicImport:Sb.opt(`boolean`),injectCreateRequireForImportRequire:Sb.opt(`boolean`),enableLegacyTypeScriptModuleInterop:Sb.opt(`boolean`),enableLegacyBabel5ModuleInterop:Sb.opt(`boolean`),sourceMapOptions:Sb.opt(`SourceMapOptions`),filePath:Sb.opt(`string`)})},{Options:wb}=(0,Sb.createCheckers)(Cb);function Tb(){K(),y7(!1)}function Eb(e){K(),r8(e)}function e8(e){$(),n8(e)}function t8(){$(),B.tokens[B.tokens.length-1].identifierRole=G.ImportDeclaration}function n8(e){let t;t=B.scopeDepth===0?G.TopLevelDeclaration:e?G.BlockScopedDeclaration:G.FunctionScopedDeclaration,B.tokens[B.tokens.length-1].identifierRole=t}function r8(e){switch(B.type){case I._this:{let e=q(0);K(),J(e);return}case I._yield:case I.name:B.type=I.name,e8(e);return;case I.bracketL:K(),i8(I.bracketR,e,!0);return;case I.braceL:h9(!0,e);return;default:W()}}function i8(e,t,n=!1,r=!1,i=0){let a=!0,o=!1,s=B.tokens.length;for(;!Y(e)&&!B.error;)if(a?a=!1:(U(I.comma),B.tokens[B.tokens.length-1].contextId=i,!o&&B.tokens[s].isType&&(B.tokens[B.tokens.length-1].isType=!0,o=!0)),!(n&&X(I.comma))){if(Y(e))break;if(X(I.ellipsis)){Eb(t),o8(),Y(I.comma),U(e);break}a8(r,t)}}function a8(e,t){e&&u8([F._public,F._protected,F._private,F._readonly,F._override]),s8(t),o8(),s8(t,!0)}function o8(){z?function(){let e=q(0);Y(I.question),X(I.colon)&&sC(),J(e)}():R&&function(){let e=q(0);Y(I.question),yx(),J(e)}()}function s8(e,t=!1){if(t||r8(e),!Y(I.eq))return;let n=B.tokens.length-1;y7(),B.tokens[n].rhsEndIndex=B.tokens.length}function c8(){return X(I.name)}function l8(){let e=B.snapshot();return K(),(X(I.bracketL)||X(I.braceL)||X(I.star)||X(I.ellipsis)||X(I.hash)||X(I.name)||B.type&I.IS_KEYWORD||X(I.string)||X(I.num)||X(I.bigint)||X(I.decimal))&&!y2()?!0:(B.restoreFromSnapshot(e),!1)}function u8(e){for(;d8(e)!==null;);}function d8(e){if(!X(I.name))return null;let t=B.contextualKeyword;if(e.indexOf(t)!==-1&&l8()){switch(t){case F._readonly:B.tokens[B.tokens.length-1].type=I._readonly;break;case F._abstract:B.tokens[B.tokens.length-1].type=I._abstract;break;case F._static:B.tokens[B.tokens.length-1].type=I._static;break;case F._public:B.tokens[B.tokens.length-1].type=I._public;break;case F._private:B.tokens[B.tokens.length-1].type=I._private;break;case F._protected:B.tokens[B.tokens.length-1].type=I._protected;break;case F._override:B.tokens[B.tokens.length-1].type=I._override;break;case F._declare:B.tokens[B.tokens.length-1].type=I._declare}return t}return null}function f8(){for($();Y(I.dot);)$()}function p8(){f8(),!y2()&&X(I.lessThan)&&m5()}function m8(){K(),xx()}function h8(){K()}function g8(){U(I._typeof),X(I._import)?_8():f8(),!y2()&&X(I.lessThan)&&m5()}function _8(){U(I._import),U(I.parenL),U(I.string),U(I.parenR),Y(I.dot)&&f8(),X(I.lessThan)&&m5()}function v8(){Y(I._const);let e=Y(I._in),t=g2(F._out);Y(I._const),(e||t)&&!X(I.name)?B.tokens[B.tokens.length-1].type=I.name:$(),Y(I._extends)&&Sx(),Y(I.eq)&&Sx()}function y8(){X(I.lessThan)&&b8()}function b8(){let e=q(0);for(X(I.lessThan)||X(I.typeParameterStart)?K():W();!Y(I.greaterThan)&&!B.error;)v8(),Y(I.comma);J(e)}function x8(e){let t=e===I.arrow;y8(),U(I.parenL),B.scopeDepth++,i8(I.parenR,!1),B.scopeDepth--,(t||X(e))&&vx(e)}function S8(){Y(I.comma)||S2()}function C8(){x8(I.colon),S8()}function w8(){let e=B.snapshot();K();let t=Y(I.name)&&X(I.colon);return B.restoreFromSnapshot(e),t}function T8(){if(!(X(I.bracketL)&&w8()))return!1;let e=q(0);return U(I.bracketL),$(),xx(),U(I.bracketR),yx(),S8(),J(e),!0}function E8(e){Y(I.question),!e&&(X(I.parenL)||X(I.lessThan))?(x8(I.colon),S8()):(yx(),S8())}function ex(){if(X(I.parenL)||X(I.lessThan)){C8();return}if(X(I._new)){K(),X(I.parenL)||X(I.lessThan)?C8():E8(!1);return}let e=!!d8([F._readonly]);T8()||((H(F._get)||H(F._set))&&l8(),y9(-1),E8(e))}function tx(){nx()}function nx(){for(U(I.braceL);!Y(I.braceR)&&!B.error;)ex()}function rx(){let e=B.snapshot(),t=ix();return B.restoreFromSnapshot(e),t}function ix(){return K(),Y(I.plus)||Y(I.minus)?H(F._readonly):(H(F._readonly)&&K(),!X(I.bracketL)||(K(),!c8())?!1:(K(),X(I._in)))}function ax(){U(I.braceL),X(I.plus)||X(I.minus)?(K(),_2(F._readonly)):g2(F._readonly),U(I.bracketL),$(),U(I._in),Sx(),g2(F._as)&&Sx(),U(I.bracketR),X(I.plus)||X(I.minus)?(K(),U(I.question)):Y(I.question),Y(I.colon)&&Sx(),S2(),U(I.braceR)}function ox(){for(U(I.bracketL);!Y(I.bracketR)&&!B.error;)sx(),Y(I.comma)}function sx(){Y(I.ellipsis)?Sx():(Sx(),Y(I.question)),Y(I.colon)&&Sx()}function cx(){U(I.parenL),Sx(),U(I.parenR)}function lx(){for(f4(),f4();!X(I.backQuote)&&!B.error;)U(I.dollarBraceL),Sx(),f4(),f4();K()}var ux;{let e=ux||={};e[e.TSFunctionType=0]=`TSFunctionType`,e[e.TSConstructorType=1]=`TSConstructorType`,e[e.TSAbstractConstructorType=2]=`TSAbstractConstructorType`}function dx(e){e===ux.TSAbstractConstructorType&&_2(F._abstract),(e===ux.TSConstructorType||e===ux.TSAbstractConstructorType)&&U(I._new);let t=B.inDisallowConditionalTypesContext;B.inDisallowConditionalTypesContext=!1,x8(I.arrow),B.inDisallowConditionalTypesContext=t}function fx(){switch(B.type){case I.name:p8();return;case I._void:case I._null:K();return;case I.string:case I.num:case I.bigint:case I.decimal:case I._true:case I._false:c9();return;case I.minus:K(),c9();return;case I._this:h8(),H(F._is)&&!y2()&&m8();return;case I._typeof:g8();return;case I._import:_8();return;case I.braceL:rx()?ax():tx();return;case I.bracketL:ox();return;case I.parenL:cx();return;case I.backQuote:lx();return;default:if(B.type&I.IS_KEYWORD){K(),B.tokens[B.tokens.length-1].type=I.name;return}}W()}function px(){if(_2(F._infer),$(),X(I._extends)){let e=B.snapshot();U(I._extends);let t=B.inDisallowConditionalTypesContext;B.inDisallowConditionalTypesContext=!0,Sx(),B.inDisallowConditionalTypesContext=t,(B.error||!B.inDisallowConditionalTypesContext&&X(I.question))&&B.restoreFromSnapshot(e)}}function mx(){if(H(F._keyof)||H(F._unique)||H(F._readonly))K(),mx();else if(H(F._infer))px();else{let e=B.inDisallowConditionalTypesContext;B.inDisallowConditionalTypesContext=!1,function(){for(fx();!y2()&&Y(I.bracketL);)Y(I.bracketR)||(Sx(),U(I.bracketR))}(),B.inDisallowConditionalTypesContext=e}}function hx(){if(Y(I.bitwiseAND),mx(),X(I.bitwiseAND))for(;Y(I.bitwiseAND);)mx()}function gx(){if(X(I.name)||X(I._this))return K(),!0;if(X(I.braceL)||X(I.bracketL)){let e=1;for(K();e>0&&!B.error;)X(I.braceL)||X(I.bracketL)?e++:(X(I.braceR)||X(I.bracketR))&&e--,K();return!0}return!1}function _x(){return K(),!!(X(I.parenR)||X(I.ellipsis)||gx()&&(X(I.colon)||X(I.comma)||X(I.question)||X(I.eq)||X(I.parenR)&&(K(),X(I.arrow))))}function vx(e){let t=q(0);U(e),bx()||Sx(),J(t)}function yx(){X(I.colon)&&xx()}function bx(){let e=B.snapshot();return H(F._asserts)?(K(),g2(F._is)?(Sx(),!0):c8()||X(I._this)?(K(),g2(F._is)&&Sx(),!0):(B.restoreFromSnapshot(e),!1)):c8()||X(I._this)?(K(),H(F._is)&&!y2()?(K(),Sx(),!0):(B.restoreFromSnapshot(e),!1)):!1}function xx(){let e=q(0);U(I.colon),Sx(),J(e)}function Sx(){if(Cx(),B.inDisallowConditionalTypesContext||y2()||!Y(I._extends))return;let e=B.inDisallowConditionalTypesContext;B.inDisallowConditionalTypesContext=!0,Cx(),B.inDisallowConditionalTypesContext=e,U(I.question),Sx(),U(I.colon),Sx()}function Cx(){X(I.lessThan)||X(I.parenL)&&function(){let e=B.snapshot(),t=_x();return B.restoreFromSnapshot(e),t}()?dx(ux.TSFunctionType):X(I._new)?dx(ux.TSConstructorType):H(F._abstract)&&h4()===I._new?dx(ux.TSAbstractConstructorType):function(){if(Y(I.bitwiseOR),hx(),X(I.bitwiseOR))for(;Y(I.bitwiseOR);)hx()}()}function wx(){if(Y(I.jsxTagStart)){B.tokens[B.tokens.length-1].type=I.typeParameterStart;let e=q(1);for(;!X(I.greaterThan)&&!B.error;)Sx(),Y(I.comma);m7(),J(e)}}function Tx(){for(;!X(I.braceL)&&!B.error;)Ex(),Y(I.comma)}function Ex(){f8(),X(I.lessThan)&&m5()}function e5(){e8(!1),y8(),Y(I._extends)&&Tx(),nx()}function t5(){e8(!1),y8(),U(I.eq),Sx(),S2()}function n5(){if(X(I.string)?c9():$(),Y(I.eq)){let e=B.tokens.length-1;y7(),B.tokens[e].rhsEndIndex=B.tokens.length}}function r5(){for(e8(!1),U(I.braceL);!Y(I.braceR)&&!B.error;)n5(),Y(I.comma)}function i5(){U(I.braceL),yw(I.braceR)}function a5(){e8(!1),Y(I.dot)?a5():i5()}function o5(){H(F._global)?$():X(I.string)?a9():W(),X(I.braceL)?i5():S2()}function s5(){t8(),U(I.eq),H(F._require)&&h4()===I.parenL?(_2(F._require),U(I.parenL),X(I.string)||W(),c9(),U(I.parenR)):f8(),S2()}function c5(){if(x2())return!1;switch(B.type){case I._function:{let e=q(1);return K(),ww(B.start,!0),J(e),!0}case I._class:{let e=q(1);return Ew(!0,!1),J(e),!0}case I._const:if(X(I._const)&&h2(F._enum)){let e=q(1);return U(I._const),_2(F._enum),B.tokens[B.tokens.length-1].type=I._enum,r5(),J(e),!0}case I._var:case I._let:{let e=q(1);return hw(B.type!==I._var),J(e),!0}case I.name:{let e=q(1),t=B.contextualKeyword,n=!1;return t===F._global?(o5(),n=!0):n=d5(t,!0),J(e),n}default:return!1}}function l5(){return d5(B.contextualKeyword,!0)}function u5(e){switch(e){case F._declare:{let e=B.tokens.length-1;if(c5())return B.tokens[e].type=I._declare,!0;break}case F._global:if(X(I.braceL))return i5(),!0;break;default:return d5(e,!1)}return!1}function d5(e,t){switch(e){case F._abstract:if(f5(t)&&X(I._class))return B.tokens[B.tokens.length-1].type=I._abstract,Ew(!0,!1),!0;break;case F._enum:if(f5(t)&&X(I.name))return B.tokens[B.tokens.length-1].type=I._enum,r5(),!0;break;case F._interface:if(f5(t)&&X(I.name)){let e=q(t?2:1);return e5(),J(e),!0}break;case F._module:if(f5(t)){if(X(I.string)){let e=q(t?2:1);return o5(),J(e),!0}if(X(I.name)){let e=q(t?2:1);return a5(),J(e),!0}}break;case F._namespace:if(f5(t)&&X(I.name)){let e=q(t?2:1);return a5(),J(e),!0}break;case F._type:if(f5(t)&&X(I.name)){let e=q(t?2:1);return t5(),J(e),!0}}return!1}function f5(e){return e?(K(),!0):!x2()}function p5(){B.type===I.bitShiftL&&(--B.pos,Z(I.lessThan)),m5()}function m5(){let e=q(0);for(U(I.lessThan);!X(I.greaterThan)&&!B.error;)Sx(),Y(I.comma);e?(U(I.greaterThan),J(e)):(J(e),o3(),U(I.greaterThan),B.tokens[B.tokens.length-1].isType=!0)}function h5(){if(X(I.name))switch(B.contextualKeyword){case F._abstract:case F._declare:case F._enum:case F._interface:case F._module:case F._namespace:case F._type:return!0}return!1}function g5(e,t){if(X(I.colon)&&vx(I.colon),!X(I.braceL)&&x2()){let t=B.tokens.length-1;for(;t>=0&&(B.tokens[t].start>=e||B.tokens[t].type===I._default||B.tokens[t].type===I._export);)B.tokens[t].isType=!0,t--}else C9(!1,t)}function _5(e,t,n){if(!y2()&&Y(I.bang))B.tokens[B.tokens.length-1].type=I.nonNullAssertion;else{if(X(I.lessThan)||X(I.bitShiftL)){let n=B.snapshot();if(!t&&n9()&&function(){let e=B.snapshot();return b8(),Tw(),X(I.colon)&&vx(I.colon),U(I.arrow),B.error?(B.restoreFromSnapshot(e),!1):(C9(!0),!0)}())return;if(p5(),!t&&Y(I.parenL)?(B.tokens[B.tokens.length-1].subscriptStartIndex=e,r9()):X(I.backQuote)?m9():(B.type===I.greaterThan||B.type!==I.parenL&&B.type&I.IS_EXPRESSION_START&&!y2())&&W(),B.error)B.restoreFromSnapshot(n);else return}else!t&&X(I.questionDot)&&h4()===I.lessThan&&(K(),B.tokens[e].isOptionalChainStart=!0,B.tokens[B.tokens.length-1].subscriptStartIndex=e,m5(),U(I.parenL),r9());t9(e,t,n)}}function v5(){if(Y(I._import))return H(F._type)&&h4()!==I.eq&&_2(F._type),s5(),!0;if(Y(I.eq))return v7(),S2(),!0;if(g2(F._as))return _2(F._namespace),$(),S2(),!0;if(H(F._type)){let e=h4();(e===I.braceL||e===I.star)&&K()}return!1}function y5(){$(),X(I.comma)||X(I.braceR)?B.tokens[B.tokens.length-1].identifierRole=G.ImportDeclaration:($(),X(I.comma)||X(I.braceR)?(B.tokens[B.tokens.length-1].identifierRole=G.ImportDeclaration,B.tokens[B.tokens.length-2].isType=!0,B.tokens[B.tokens.length-1].isType=!0):($(),X(I.comma)||X(I.braceR)?(B.tokens[B.tokens.length-3].identifierRole=G.ImportAccess,B.tokens[B.tokens.length-1].identifierRole=G.ImportDeclaration):($(),B.tokens[B.tokens.length-3].identifierRole=G.ImportAccess,B.tokens[B.tokens.length-1].identifierRole=G.ImportDeclaration,B.tokens[B.tokens.length-4].isType=!0,B.tokens[B.tokens.length-3].isType=!0,B.tokens[B.tokens.length-2].isType=!0,B.tokens[B.tokens.length-1].isType=!0)))}function b5(){$(),X(I.comma)||X(I.braceR)?B.tokens[B.tokens.length-1].identifierRole=G.ExportAccess:($(),X(I.comma)||X(I.braceR)?(B.tokens[B.tokens.length-1].identifierRole=G.ExportAccess,B.tokens[B.tokens.length-2].isType=!0,B.tokens[B.tokens.length-1].isType=!0):($(),X(I.comma)||X(I.braceR)?B.tokens[B.tokens.length-3].identifierRole=G.ExportAccess:($(),B.tokens[B.tokens.length-3].identifierRole=G.ExportAccess,B.tokens[B.tokens.length-4].isType=!0,B.tokens[B.tokens.length-3].isType=!0,B.tokens[B.tokens.length-2].isType=!0,B.tokens[B.tokens.length-1].isType=!0)))}function x5(){if(H(F._abstract)&&h4()===I._class)return B.type=I._abstract,K(),Ew(!0,!0),!0;if(H(F._interface)){let e=q(2);return d5(F._interface,!0),J(e),!0}return!1}function S5(){if(B.type===I._const){let e=_4();if(e.type===I.name&&e.contextualKeyword===F._enum)return U(I._const),_2(F._enum),B.tokens[B.tokens.length-1].type=I._enum,r5(),!0}return!1}function C5(e){let t=B.tokens.length;u8([F._abstract,F._readonly,F._declare,F._static,F._override]);let n=B.tokens.length;if(T8()){let r=e?t-1:t;for(let e=r;e<n;e++)B.tokens[e].isType=!0;return!0}return!1}function w5(){let e=g2(F._declare);e&&(B.tokens[B.tokens.length-1].type=I._declare);let t=!1;if(X(I.name)){if(e){let e=q(2);t=l5(),J(e)}else t=l5()}if(!t){if(e){let e=q(2);EC(!0),J(e)}else EC(!0)}}function T5(e){if(e&&(X(I.lessThan)||X(I.bitShiftL))&&p5(),g2(F._implements)){B.tokens[B.tokens.length-1].type=I._implements;let e=q(1);Tx(),J(e)}}function E5(e,t){if(!X(I.lessThan))return b7(e,t);let n=B.snapshot(),r=b7(e,t);if(B.error)B.restoreFromSnapshot(n);else return r;return B.type=I.typeParameterStart,b8(),(r=b7(e,t))||W(),r}function e7(e,t){if(!X(I.lessThan))return b7(e,t);let n=B.snapshot();b8();let r=b7(e,t);if(r||W(),B.error)B.restoreFromSnapshot(n);else return r;return b7(e,t)}function t7(){if(X(I.colon)){let e=B.snapshot();vx(I.colon),v2()&&W(),X(I.arrow)||W(),B.error&&B.restoreFromSnapshot(e)}return Y(I.arrow)}function n7(){let e=!1,t=!1;for(;;){if(B.pos>=V.length){W(`Unterminated JSX contents`);return}let n=V.charCodeAt(B.pos);if(n===L.lessThan||n===L.leftCurlyBrace){if(B.pos===B.start){if(n===L.lessThan){B.pos++,Z(I.jsxTagStart);return}l3(n);return}Z(e&&!t?I.jsxEmptyText:I.jsxText);return}n===L.lineFeed?e=!0:n!==L.space&&n!==L.carriageReturn&&n!==L.tab&&(t=!0),B.pos++}}function r7(e){for(B.pos++;;){if(B.pos>=V.length){W(`Unterminated string constant`);return}if(V.charCodeAt(B.pos)===e){B.pos++;break}B.pos++}Z(I.string)}function i7(){let e;do{if(B.pos>V.length){W(`Unexpectedly reached the end of input.`);return}e=V.charCodeAt(++B.pos)}while(e4[e]||e===L.dash);Z(I.jsxName)}function a7(){m7()}function o7(e){a7(),Y(I.colon)?a7():B.tokens[B.tokens.length-1].identifierRole=e}function s7(){let e=B.tokens.length;o7(G.Access);let t=!1;for(;X(I.dot);)t=!0,m7(),a7();if(!t){let t=B.tokens[e],n=V.charCodeAt(t.start);n>=L.lowercaseA&&n<=L.lowercaseZ&&(t.identifierRole=null)}}function c7(){switch(B.type){case I.braceL:K(),v7(),m7();return;case I.jsxTagStart:p7(),m7();return;case I.string:m7();return;default:W(`JSX value should be either an expression or a quoted JSX text`)}}function l7(){U(I.ellipsis),v7()}function u7(e){if(X(I.jsxTagEnd))return!1;s7(),R&&wx();let t=!1;for(;!X(I.slash)&&!X(I.jsxTagEnd)&&!B.error;)Y(I.braceL)?(t=!0,U(I.ellipsis),y7(),m7()):(t&&B.end-B.start===3&&V.charCodeAt(B.start)===L.lowercaseK&&V.charCodeAt(B.start+1)===L.lowercaseE&&V.charCodeAt(B.start+2)===L.lowercaseY&&(B.tokens[e].jsxRole=i4.KeyAfterPropSpread),o7(G.ObjectKey),X(I.eq)&&(m7(),c7()));let n=X(I.slash);return n&&m7(),n}function d7(){X(I.jsxTagEnd)||s7()}function f7(){let e=B.tokens.length-1;B.tokens[e].jsxRole=i4.NoChildren;let t=0;if(!u7(e))for(h7();;)switch(B.type){case I.jsxTagStart:if(m7(),X(I.slash)){m7(),d7(),B.tokens[e].jsxRole!==i4.KeyAfterPropSpread&&(t===1?B.tokens[e].jsxRole=i4.OneChild:t>1&&(B.tokens[e].jsxRole=i4.StaticChildren));return}t++,f7(),h7();break;case I.jsxText:t++,h7();break;case I.jsxEmptyText:h7();break;case I.braceL:K(),X(I.ellipsis)?(l7(),h7(),t+=2):(X(I.braceR)||(t++,v7()),h7());break;default:W();return}}function p7(){m7(),f7()}function m7(){B.tokens.push(new d4),w4(),B.start=B.pos;let e=V.charCodeAt(B.pos);if(t4[e])i7();else if(e===L.quotationMark||e===L.apostrophe)r7(e);else switch(++B.pos,e){case L.greaterThan:Z(I.jsxTagEnd);break;case L.lessThan:Z(I.jsxTagStart);break;case L.slash:Z(I.slash);break;case L.equalsTo:Z(I.eq);break;case L.leftCurlyBrace:Z(I.braceL);break;case L.dot:Z(I.dot);break;case L.colon:Z(I.colon);break;default:W()}}function h7(){B.tokens.push(new d4),B.start=B.pos,n7()}function g7(e){if(X(I.question)){let e=h4();if(e===I.colon||e===I.comma||e===I.parenR)return}x7(e)}var _7=class{constructor(e){this.stop=e}};function v7(e=!1){if(y7(e),X(I.comma))for(;Y(I.comma);)y7(e)}function y7(e=!1,t=!1){return R?function(e,t){return c2?E5(e,t):e7(e,t)}(e,t):z?xC(e,t):b7(e,t)}function b7(e,t){if(X(I._yield))return K(),!X(I.semi)&&!v2()&&(Y(I.star),y7()),!1;(X(I.parenL)||X(I.name)||X(I._yield))&&(B.potentialArrowAt=B.start);let n=function(e){let t=B.tokens.length;return C7()?!0:(S7(t,-1,e),!1)}(e)?!0:(function(e){R||z?g7(e):x7(e)}(e),!1);return t&&f9(),B.type&I.IS_ASSIGN?(K(),y7(e),!1):n}function x7(e){Y(I.question)&&(y7(),U(I.colon),y7(e))}function S7(e,t,n){if(R&&(I._in&I.PRECEDENCE_MASK)>t&&!y2()&&(g2(F._as)||g2(F._satisfies))){let r=q(1);Sx(),J(r),o3(),S7(e,t,n);return}let r=B.type&I.PRECEDENCE_MASK;if(r>0&&(!n||!X(I._in))&&r>t){let i=B.type;K(),i===I.nullishCoalescing&&(B.tokens[B.tokens.length-1].nullishStartIndex=e);let a=B.tokens.length;C7(),S7(a,i&I.IS_RIGHT_ASSOCIATIVE?r-1:r,n),i===I.nullishCoalescing&&(B.tokens[e].numNullishCoalesceStarts++,B.tokens[B.tokens.length-1].numNullishCoalesceEnds++),S7(e,t,n)}}function C7(){if(R&&!c2&&Y(I.lessThan))return function(){let e=q(1);Sx(),U(I.greaterThan),J(e),C7()}(),!1;if(H(F._module)&&b4()===L.leftCurlyBrace&&!b2())return _2(F._module),U(I.braceL),yw(I.braceR),!1;if(B.type&I.IS_PREFIX)return K(),C7(),!1;if(w7())return!0;for(;B.type&I.IS_POSTFIX&&!v2();)B.type===I.preIncDec&&(B.type=I.postIncDec),K();return!1}function w7(){let e=B.tokens.length;return a9()?!0:(T7(e),B.tokens.length>e&&B.tokens[e].isOptionalChainStart&&(B.tokens[B.tokens.length-1].isOptionalChainEnd=!0),!1)}function T7(e,t=!1){z?CC(e,t):E7(e,t)}function E7(e,t=!1){let n=new _7(!1);do e9(e,t,n);while(!n.stop&&!B.error)}function e9(e,t,n){R?_5(e,t,n):z?uC(e,t,n):t9(e,t,n)}function t9(e,t,n){if(!t&&Y(I.doubleColon))i9(),n.stop=!0,T7(e,t);else if(X(I.questionDot)){if(B.tokens[e].isOptionalChainStart=!0,t&&h4()===I.parenL){n.stop=!0;return}K(),B.tokens[B.tokens.length-1].subscriptStartIndex=e,Y(I.bracketL)?(v7(),U(I.bracketR)):Y(I.parenL)?r9():o9()}else if(Y(I.dot))B.tokens[B.tokens.length-1].subscriptStartIndex=e,o9();else if(Y(I.bracketL))B.tokens[B.tokens.length-1].subscriptStartIndex=e,v7(),U(I.bracketR);else if(!t&&X(I.parenL)){if(n9()){let t=B.snapshot(),r=B.tokens.length;K(),B.tokens[B.tokens.length-1].subscriptStartIndex=e;let i=u2();B.tokens[B.tokens.length-1].contextId=i,r9(),B.tokens[B.tokens.length-1].contextId=i,(X(I.colon)||X(I.arrow))&&(B.restoreFromSnapshot(t),n.stop=!0,B.scopeDepth++,Tw(),function(e){R?X(I.colon)&&xx():z&&bC(),U(I.arrow),x9(e)}(r))}else{K(),B.tokens[B.tokens.length-1].subscriptStartIndex=e;let t=u2();B.tokens[B.tokens.length-1].contextId=t,r9(),B.tokens[B.tokens.length-1].contextId=t}}else X(I.backQuote)?m9():n.stop=!0}function n9(){return B.tokens[B.tokens.length-1].contextualKeyword===F._async&&!v2()}function r9(){let e=!0;for(;!Y(I.parenR)&&!B.error;){if(e)e=!1;else if(U(I.comma),Y(I.parenR))break;T9(!1)}}function i9(){let e=B.tokens.length;a9(),T7(e,!0)}function a9(){if(Y(I.modulo))return $(),!1;if(X(I.jsxText)||X(I.jsxEmptyText))return c9(),!1;if(X(I.lessThan)&&c2)return B.type=I.jsxTagStart,p7(),K(),!1;let e=B.potentialArrowAt===B.start;switch(B.type){case I.slash:case I.assign:p4();case I._super:case I._this:case I.regexp:case I.num:case I.bigint:case I.decimal:case I.string:case I._null:case I._true:case I._false:return K(),!1;case I._import:return K(),X(I.dot)&&(B.tokens[B.tokens.length-1].type=I.name,K(),$()),!1;case I.name:{let t=B.tokens.length,n=B.start,r=B.contextualKeyword;return $(),r===F._await?(E9(),!1):r===F._async&&X(I._function)&&!v2()?(K(),ww(n,!1),!1):e&&r===F._async&&!v2()&&X(I.name)?(B.scopeDepth++,e8(!1),U(I.arrow),x9(t),!0):X(I._do)&&!v2()?(K(),vw(),!1):e&&!v2()&&X(I.arrow)?(B.scopeDepth++,n8(!1),U(I.arrow),x9(t),!0):(B.tokens[B.tokens.length-1].identifierRole=G.Access,!1)}case I._do:return K(),vw(),!1;case I.parenL:return u9(e);case I.bracketL:return K(),w9(I.bracketR,!0),!1;case I.braceL:return h9(!1,!1),!1;case I._function:return s9(),!1;case I.at:nw();case I._class:return Ew(!1),!1;case I._new:return p9(),!1;case I.backQuote:return m9(),!1;case I.doubleColon:return K(),i9(),!1;case I.hash:{let e=b4();return t4[e]||e===L.backslash?o9():K(),!1}default:return W(),!1}}function o9(){Y(I.hash),$()}function s9(){let e=B.start;$(),Y(I.dot)&&$(),ww(e,!1)}function c9(){K()}function l9(){U(I.parenL),v7(),U(I.parenR)}function u9(e){let t=B.snapshot(),n=B.tokens.length;U(I.parenL);let r=!0;for(;!X(I.parenR)&&!B.error;){if(r)r=!1;else if(U(I.comma),X(I.parenR))break;if(X(I.ellipsis)){Eb(!1),f9();break}y7(!1,!0)}return U(I.parenR),e&&(X(I.colon)||!v2())&&d9()?(B.restoreFromSnapshot(t),B.scopeDepth++,Tw(),d9(),x9(n),!B.error||(B.restoreFromSnapshot(t),u9(!1),!1)):!1}function d9(){return R?t7():z?SC():Y(I.arrow)}function f9(){(R||z)&&(m4(I.question),X(I.colon)&&(R?xx():z&&sC()))}function p9(){U(I._new),Y(I.dot)?$():(i9(),Y(I.questionDot),z&&dC(),Y(I.parenL)&&w9(I.parenR))}function m9(){for(f4(),f4();!X(I.backQuote)&&!B.error;)U(I.dollarBraceL),v7(),f4(),f4();K()}function h9(e,t){let n=u2(),r=!0;for(K(),B.tokens[B.tokens.length-1].contextId=n;!Y(I.braceR)&&!B.error;){if(r)r=!1;else if(U(I.comma),Y(I.braceR))break;let i=!1;if(X(I.ellipsis)){let n=B.tokens.length;if(Tb(),e&&(B.tokens.length===n+2&&n8(t),Y(I.braceR)))break}else e||(i=Y(I.star)),!e&&H(F._async)?(i&&W(),$(),X(I.colon)||X(I.parenL)||X(I.braceR)||X(I.eq)||X(I.comma)||(X(I.star)&&(K(),i=!0),y9(n))):y9(n),v9(e,t,n)}B.tokens[B.tokens.length-1].contextId=n}function g9(e,t){let n=B.start;return X(I.parenL)?(e&&W(),b9(n,!1),!0):!e&&(X(I.string)||X(I.num)||X(I.bracketL)||X(I.name)||B.type&I.IS_KEYWORD)?(y9(t),b9(n,!1),!0):!1}function _9(e,t){if(Y(I.colon)){e?s8(t):y7(!1);return}let n;n=e?B.scopeDepth===0?G.ObjectShorthandTopLevelDeclaration:t?G.ObjectShorthandBlockScopedDeclaration:G.ObjectShorthandFunctionScopedDeclaration:G.ObjectShorthand,B.tokens[B.tokens.length-1].identifierRole=n,s8(t,!0)}function v9(e,t,n){R?y8():z&&X(I.lessThan)&&(fS(),X(I.parenL)||W()),g9(e,n)||_9(e,t)}function y9(e){z&&lC(),Y(I.bracketL)?(B.tokens[B.tokens.length-1].contextId=e,y7(),U(I.bracketR),B.tokens[B.tokens.length-1].contextId=e):(X(I.num)||X(I.string)||X(I.bigint)||X(I.decimal)?a9():o9(),B.tokens[B.tokens.length-1].identifierRole=G.ObjectKey,B.tokens[B.tokens.length-1].contextId=e)}function b9(e,t){let n=u2();B.scopeDepth++;let r=B.tokens.length;Tw(t,n),S9(e,n);let i=B.tokens.length;B.scopes.push(new a2(r,i,!0)),B.scopeDepth--}function x9(e){C9(!0);let t=B.tokens.length;B.scopes.push(new a2(e,t,!0)),B.scopeDepth--}function S9(e,t=0){R?g5(e,t):z?function(e){X(I.colon)&&nS(),C9(!1,e)}(t):C9(!1,t)}function C9(e,t=0){e&&!X(I.braceL)?y7():vw(!0,t)}function w9(e,t=!1){let n=!0;for(;!Y(e)&&!B.error;){if(n)n=!1;else if(U(I.comma),Y(e))break;T9(t)}}function T9(e){e&&X(I.comma)||(X(I.ellipsis)?(Tb(),f9()):X(I.question)?K():y7(!1,!0))}function $(){K(),B.tokens[B.tokens.length-1].type=I.name}function E9(){C7()}function eS(e){let t=q(0);U(e||I.colon),oC(),J(t)}function tS(){U(I.modulo),_2(F._checks),Y(I.parenL)&&(v7(),U(I.parenR))}function nS(){let e=q(0);U(I.colon),X(I.modulo)?tS():(oC(),X(I.modulo)&&tS()),J(e)}function rS(){X(I._class)?(K(),aS(!0)):X(I._function)?(K(),$(),X(I.lessThan)&&fS(),U(I.parenL),tC(),U(I.parenR),nS(),S2()):X(I._var)?(K(),cC(),S2()):g2(F._module)?Y(I.dot)?(_2(F._exports),sC(),S2()):function(){for(X(I.string)?a9():$(),U(I.braceL);!X(I.braceR)&&!B.error;)X(I._import)?(K(),yT()):W();U(I.braceR)}():H(F._type)?(K(),lS()):H(F._opaque)?(K(),uS(!0)):H(F._interface)?(K(),aS()):X(I._export)?iS():W()}function iS(){U(I._export),Y(I._default)?X(I._function)||X(I._class)?rS():(oC(),S2()):X(I._var)||X(I._function)||X(I._class)||H(F._opaque)?rS():X(I.star)||X(I.braceL)||H(F._interface)||H(F._type)||H(F._opaque)?lT():W()}function aS(e=!1){if(cS(),X(I.lessThan)&&fS(),Y(I._extends))do oS();while(!e&&Y(I.comma));if(H(F._mixins)){K();do oS();while(Y(I.comma))}if(H(F._implements)){K();do oS();while(Y(I.comma))}bS(e,!1,e)}function oS(){CS(!1),X(I.lessThan)&&pS()}function sS(){aS()}function cS(){$()}function lS(){cS(),X(I.lessThan)&&fS(),eS(I.eq),S2()}function uS(e){_2(F._type),cS(),X(I.lessThan)&&fS(),X(I.colon)&&eS(I.colon),e||eS(I.eq),S2()}function dS(){lC(),cC(),Y(I.eq)&&oC()}function fS(){let e=q(0);X(I.lessThan)||X(I.typeParameterStart)?K():W();do dS(),X(I.greaterThan)||U(I.comma);while(!X(I.greaterThan)&&!B.error);U(I.greaterThan),J(e)}function pS(){let e=q(0);for(U(I.lessThan);!X(I.greaterThan)&&!B.error;)oC(),X(I.greaterThan)||U(I.comma);U(I.greaterThan),J(e)}function mS(){if(_2(F._interface),Y(I._extends))do oS();while(Y(I.comma));bS(!1,!1,!1)}function hS(){X(I.num)||X(I.string)?a9():$()}function gS(){h4()===I.colon?(hS(),eS()):oC(),U(I.bracketR),eS()}function _S(){hS(),U(I.bracketR),U(I.bracketR),X(I.lessThan)||X(I.parenL)?vS():(Y(I.question),eS())}function vS(){for(X(I.lessThan)&&fS(),U(I.parenL);!X(I.parenR)&&!X(I.ellipsis)&&!B.error;)eC(),X(I.parenR)||U(I.comma);Y(I.ellipsis)&&eC(),U(I.parenR),eS()}function yS(){vS()}function bS(e,t,n){let r;for(t&&X(I.braceBarL)?(U(I.braceBarL),r=I.braceBarR):(U(I.braceL),r=I.braceR);!X(r)&&!B.error;){if(n&&H(F._proto)){let t=h4();t!==I.colon&&t!==I.question&&(K(),e=!1)}if(e&&H(F._static)){let e=h4();e!==I.colon&&e!==I.question&&K()}if(lC(),Y(I.bracketL))Y(I.bracketL)?_S():gS();else if(X(I.parenL)||X(I.lessThan))yS();else{if(H(F._get)||H(F._set)){let e=h4();(e===I.name||e===I.string||e===I.num)&&K()}xS()}SS()}U(r)}function xS(){if(X(I.ellipsis)){if(U(I.ellipsis),Y(I.comma)||Y(I.semi),X(I.braceR))return;oC()}else hS(),X(I.lessThan)||X(I.parenL)?vS():(Y(I.question),eS())}function SS(){Y(I.semi)||Y(I.comma)||X(I.braceR)||X(I.braceBarR)||W()}function CS(e){for(e||$();Y(I.dot);)$()}function wS(){CS(!0),X(I.lessThan)&&pS()}function TS(){U(I._typeof),nC()}function ES(){for(U(I.bracketL);B.pos<V.length&&!X(I.bracketR)&&(oC(),!X(I.bracketR));)U(I.comma);U(I.bracketR)}function eC(){let e=h4();e===I.colon||e===I.question?($(),Y(I.question),eS()):oC()}function tC(){for(;!X(I.parenR)&&!X(I.ellipsis)&&!B.error;)eC(),X(I.parenR)||U(I.comma);Y(I.ellipsis)&&eC()}function nC(){let e=!1,t=B.noAnonFunctionType;switch(B.type){case I.name:if(H(F._interface)){mS();return}$(),wS();return;case I.braceL:bS(!1,!1,!1);return;case I.braceBarL:bS(!1,!0,!1);return;case I.bracketL:ES();return;case I.lessThan:fS(),U(I.parenL),tC(),U(I.parenR),U(I.arrow),oC();return;case I.parenL:if(K(),!X(I.parenR)&&!X(I.ellipsis)){if(X(I.name)){let t=h4();e=t!==I.question&&t!==I.colon}else e=!0}if(e){if(B.noAnonFunctionType=!1,oC(),B.noAnonFunctionType=t,B.noAnonFunctionType||!(X(I.comma)||X(I.parenR)&&h4()===I.arrow)){U(I.parenR);return}Y(I.comma)}tC(),U(I.parenR),U(I.arrow),oC();return;case I.minus:K(),c9();return;case I.string:case I.num:case I._true:case I._false:case I._null:case I._this:case I._void:case I.star:K();return;default:if(B.type===I._typeof){TS();return}if(B.type&I.IS_KEYWORD){K(),B.tokens[B.tokens.length-1].type=I.name;return}}W()}function rC(){Y(I.question)?rC():function(){for(nC();!v2()&&(X(I.bracketL)||X(I.questionDot));)Y(I.questionDot),U(I.bracketL),Y(I.bracketR)||(oC(),U(I.bracketR))}()}function iC(){rC(),!B.noAnonFunctionType&&Y(I.arrow)&&oC()}function aC(){for(Y(I.bitwiseAND),iC();Y(I.bitwiseAND);)iC()}function oC(){for(Y(I.bitwiseOR),aC();Y(I.bitwiseOR);)aC()}function sC(){eS()}function cC(){$(),X(I.colon)&&sC()}function lC(){(X(I.plus)||X(I.minus))&&(K(),B.tokens[B.tokens.length-1].isType=!0)}function uC(e,t,n){if(X(I.questionDot)&&h4()===I.lessThan){if(t){n.stop=!0;return}K(),pS(),U(I.parenL),r9()}else{if(!t&&X(I.lessThan)){let e=B.snapshot();if(pS(),U(I.parenL),r9(),B.error)B.restoreFromSnapshot(e);else return}t9(e,t,n)}}function dC(){if(X(I.lessThan)){let e=B.snapshot();pS(),B.error&&B.restoreFromSnapshot(e)}}function fC(){if(X(I.name)&&B.contextualKeyword===F._interface){let e=q(0);return K(),sS(),J(e),!0}return H(F._enum)?(wC(),!0):!1}function pC(e){if(e===F._declare){if(X(I._class)||X(I.name)||X(I._function)||X(I._var)||X(I._export)){let e=q(1);rS(),J(e)}}else if(X(I.name)){if(e===F._interface){let e=q(1);sS(),J(e)}else if(e===F._type){let e=q(1);lS(),J(e)}else if(e===F._opaque){let e=q(1);uS(!1),J(e)}}S2()}function mC(){if(H(F._type)){let e=q(1);K(),X(I.braceL)?(gT(),pT()):lS(),J(e)}else if(H(F._opaque)){let e=q(1);K(),uS(!1),J(e)}else if(H(F._interface)){let e=q(1);K(),sS(),J(e)}else EC(!0)}function hC(){if(g2(F._type)){let e=q(2);mT(),J(e)}else mT()}function gC(e){if(e&&X(I.lessThan)&&pS(),H(F._implements)){let e=q(0);K(),B.tokens[B.tokens.length-1].type=I._implements;do cS(),X(I.lessThan)&&pS();while(Y(I.comma));J(e)}}function _C(){if(X(I._typeof)||H(F._type)){let e=_4();(function(e){return(e.type===I.name||!!(e.type&I.IS_KEYWORD))&&e.contextualKeyword!==F._from}(e)||e.type===I.braceL||e.type===I.star)&&K()}}function vC(){let e=B.contextualKeyword===F._type||B.type===I._typeof;e?K():$(),H(F._as)&&!h2(F._as)?($(),e&&!X(I.name)&&!(B.type&I.IS_KEYWORD)||$()):(e&&(X(I.name)||B.type&I.IS_KEYWORD)&&$(),g2(F._as)&&$())}function yC(){if(X(I.lessThan)){let e=q(0);fS(),J(e)}}function bC(){if(X(I.colon)){let e=B.noAnonFunctionType;B.noAnonFunctionType=!0,sC(),B.noAnonFunctionType=e}}function xC(e,t){if(X(I.lessThan)){let n=B.snapshot(),r=b7(e,t);if(B.error)B.restoreFromSnapshot(n),B.type=I.typeParameterStart;else return r;let i=q(0);if(fS(),J(i),r=b7(e,t))return!0;W()}return b7(e,t)}function SC(){if(X(I.colon)){let e=q(0),t=B.snapshot(),n=B.noAnonFunctionType;B.noAnonFunctionType=!0,nS(),B.noAnonFunctionType=n,v2()&&W(),X(I.arrow)||W(),B.error&&B.restoreFromSnapshot(t),J(e)}return Y(I.arrow)}function CC(e,t=!1){if(B.tokens[B.tokens.length-1].contextualKeyword===F._async&&X(I.lessThan)){let e=B.snapshot();if(function(){B.scopeDepth++;let e=B.tokens.length;return Tw(),d9()?(x9(e),!0):!1}()&&!B.error)return;B.restoreFromSnapshot(e)}E7(e,t)}function wC(){_2(F._enum),B.tokens[B.tokens.length-1].type=I._enum,$(),g2(F._of)&&K(),U(I.braceL),function(){for(;!X(I.braceR)&&!B.error&&!Y(I.ellipsis);)TC(),X(I.braceR)||U(I.comma)}(),U(I.braceR)}function TC(){$(),Y(I.eq)&&K()}function EC(e){z&&fC()||(X(I.at)&&nw(),ew(e))}function ew(e){if(R&&S5())return;let t=B.type;switch(t){case I._break:case I._continue:iw();return;case I._debugger:aw();return;case I._do:ow();return;case I._for:sw();return;case I._function:if(h4()===I.dot)break;e||W(),lw();return;case I._class:e||W(),Ew(!0);return;case I._if:uw();return;case I._return:dw();return;case I._switch:fw();return;case I._throw:pw();return;case I._try:mw();return;case I._let:case I._const:e||W();case I._var:hw(t!==I._var);return;case I._while:gw();return;case I.braceL:vw();return;case I.semi:_w();return;case I._export:case I._import:{let e=h4();if(e===I.parenL||e===I.dot)break;K(),t===I._import?yT():lT();return}case I.name:if(B.contextualKeyword===F._async){let e=B.start,t=B.snapshot();if(K(),X(I._function)&&!v2()){U(I._function),ww(e,!0);return}B.restoreFromSnapshot(t)}else if(B.contextualKeyword===F._using&&!b2()&&h4()===I.name){hw(!0);return}else if(tw()){_2(F._await),hw(!0);return}}let n=B.tokens.length;v7();let r=null;if(B.tokens.length===n+1){let e=B.tokens[B.tokens.length-1];e.type===I.name&&(r=e.contextualKeyword)}r==null?S2():Y(I.colon)?EC(!0):function(e){R?function(e){u5(e)||S2()}(e):z?pC(e):S2()}(r)}function tw(){if(!H(F._await))return!1;let e=B.snapshot();return K(),!H(F._using)||y2()||(K(),!X(I.name)||y2())?(B.restoreFromSnapshot(e),!1):(B.restoreFromSnapshot(e),!0)}function nw(){for(;X(I.at);)rw()}function rw(){if(K(),Y(I.parenL))v7(),U(I.parenR);else{for($();Y(I.dot);)$();R&&(X(I.lessThan)||X(I.bitShiftL))&&p5(),Y(I.parenL)&&r9()}}function iw(){K(),x2()||($(),S2())}function aw(){K(),S2()}function ow(){K(),EC(!1),U(I._while),l9(),Y(I.semi)}function sw(){B.scopeDepth++;let e=B.tokens.length;cw();let t=B.tokens.length;B.scopes.push(new a2(e,t,!1)),B.scopeDepth--}function cw(){K();let e=!1;if(H(F._await)&&(e=!0,K()),U(I.parenL),X(I.semi)){e&&W(),bw();return}let t=tw();if(t||X(I._var)||X(I._let)||X(I._const)||H(F._using)&&!h2(F._of)){if(t&&_2(F._await),K(),Sw(!0,B.type!==I._var),X(I._in)||H(F._of)){xw(e);return}bw()}else v7(!0),X(I._in)||H(F._of)?xw(e):(e&&W(),bw())}function lw(){let e=B.start;K(),ww(e,!0)}function uw(){K(),l9(),EC(!1),Y(I._else)&&EC(!1)}function dw(){K(),x2()||(v7(),S2())}function fw(){K(),l9(),B.scopeDepth++;let e=B.tokens.length;for(U(I.braceL);!X(I.braceR)&&!B.error;)if(X(I._case)||X(I._default)){let e=X(I._case);K(),e&&v7(),U(I.colon)}else EC(!0);K();let t=B.tokens.length;B.scopes.push(new a2(e,t,!1)),B.scopeDepth--}function pw(){K(),v7(),S2()}function mw(){if(K(),vw(),X(I._catch)){K();let e=null;if(X(I.parenL)&&(B.scopeDepth++,e=B.tokens.length,U(I.parenL),r8(!0),R&&yx(),U(I.parenR)),vw(),e!=null){let t=B.tokens.length;B.scopes.push(new a2(e,t,!1)),B.scopeDepth--}}Y(I._finally)&&vw()}function hw(e){K(),Sw(!1,e),S2()}function gw(){K(),l9(),EC(!1)}function _w(){K()}function vw(e=!1,t=0){let n=B.tokens.length;B.scopeDepth++,U(I.braceL),t&&(B.tokens[B.tokens.length-1].contextId=t),yw(I.braceR),t&&(B.tokens[B.tokens.length-1].contextId=t);let r=B.tokens.length;B.scopes.push(new a2(n,r,e)),B.scopeDepth--}function yw(e){for(;!Y(e)&&!B.error;)EC(!0)}function bw(){U(I.semi),X(I.semi)||v7(),U(I.semi),X(I.parenR)||v7(),U(I.parenR),EC(!1)}function xw(e){e?g2(F._of):K(),v7(),U(I.parenR),EC(!1)}function Sw(e,t){for(;;){if(Cw(t),Y(I.eq)){let t=B.tokens.length-1;y7(e),B.tokens[t].rhsEndIndex=B.tokens.length}if(!Y(I.comma))break}}function Cw(e){r8(e),R?function(){let e=q(0);y2()||Y(I.bang),yx(),J(e)}():z&&X(I.colon)&&sC()}function ww(e,t,n=!1){X(I.star)&&K(),t&&!n&&!X(I.name)&&!X(I._yield)&&W();let r=null;X(I.name)&&(t||(r=B.tokens.length,B.scopeDepth++),e8(!1));let i=B.tokens.length;B.scopeDepth++,Tw(),S9(e);let a=B.tokens.length;B.scopes.push(new a2(i,a,!0)),B.scopeDepth--,r!==null&&(B.scopes.push(new a2(r,a,!0)),B.scopeDepth--)}function Tw(e=!1,t=0){R?y8():z&&yC(),U(I.parenL),t&&(B.tokens[B.tokens.length-1].contextId=t),i8(I.parenR,!1,!1,e,t),t&&(B.tokens[B.tokens.length-1].contextId=t)}function Ew(e,t=!1){let n=u2();K(),B.tokens[B.tokens.length-1].contextId=n,B.tokens[B.tokens.length-1].isExpression=!e;let r=null;e||(r=B.tokens.length,B.scopeDepth++),cT(e,t),function(){let e=!1;Y(I._extends)?(w7(),e=!0):e=!1,R?T5(e):z&&gC(e)}();let i=B.tokens.length;if(function(e){for(U(I.braceL);!Y(I.braceR)&&!B.error;)Y(I.semi)||(X(I.at)?rw():nT(B.start,e))}(n),!B.error&&(B.tokens[i].contextId=n,B.tokens[B.tokens.length-1].contextId=n,r!==null)){let e=B.tokens.length;B.scopes.push(new a2(r,e,!1)),B.scopeDepth--}}function eT(){return X(I.eq)||X(I.semi)||X(I.braceR)||X(I.bang)||X(I.colon)}function tT(){return X(I.parenL)||X(I.lessThan)}function nT(e,t){R&&u8([F._declare,F._public,F._protected,F._private,F._override]);let n=!1;if(X(I.name)&&B.contextualKeyword===F._static){if($(),tT()){iT(e,!1);return}if(eT()){sT();return}if(B.tokens[B.tokens.length-1].type=I._static,n=!0,X(I.braceL)){B.tokens[B.tokens.length-1].contextId=t,vw();return}}rT(e,n,t)}function rT(e,t,n){if(R&&C5(t))return;if(Y(I.star)){aT(n),iT(e,!1);return}aT(n);let r=!1,i=B.tokens[B.tokens.length-1];i.contextualKeyword===F._constructor&&(r=!0),oT(),tT()?iT(e,r):eT()?sT():i.contextualKeyword===F._async&&!x2()?(B.tokens[B.tokens.length-1].type=I._async,X(I.star)&&K(),aT(n),oT(),iT(e,!1)):(i.contextualKeyword===F._get||i.contextualKeyword===F._set)&&!(x2()&&X(I.star))?(i.contextualKeyword===F._get?B.tokens[B.tokens.length-1].type=I._get:B.tokens[B.tokens.length-1].type=I._set,aT(n),iT(e,!1)):i.contextualKeyword===F._accessor&&!x2()?(aT(n),sT()):x2()?sT():W()}function iT(e,t){R?y8():z&&X(I.lessThan)&&fS(),b9(e,t)}function aT(e){y9(e)}function oT(){if(R){let e=q(0);Y(I.question),J(e)}}function sT(){if(R?(m4(I.bang),yx()):z&&X(I.colon)&&sC(),X(I.eq)){let e=B.tokens.length;K(),y7(),B.tokens[e].rhsEndIndex=B.tokens.length}S2()}function cT(e,t=!1){(!R||e&&!t||!H(F._implements))&&(X(I.name)&&e8(!0),R?y8():z&&X(I.lessThan)&&fS())}function lT(){let e=B.tokens.length-1;R&&v5()||((z?X(I.star)||H(F._type)&&h4()===I.star:X(I.star))?z?hC():mT():dT()?($(),X(I.comma)&&h4()===I.star?(U(I.comma),U(I.star),_2(F._as),$()):fT(),pT()):Y(I._default)?uT():hT()?R?w5():z?mC():EC(!0):(gT(),pT()),B.tokens[e].rhsEndIndex=B.tokens.length)}function uT(){if(R&&x5()||z&&H(F._enum)&&(wC(),1))return;let e=B.start;Y(I._function)?ww(e,!0,!0):H(F._async)&&h4()===I._function?(g2(F._async),Y(I._function),ww(e,!0,!0)):X(I._class)?Ew(!0,!0):X(I.at)?(nw(),Ew(!0,!0)):(y7(),S2())}function dT(){if(R&&h5()||z&&X(I.name)&&(B.contextualKeyword===F._type||B.contextualKeyword===F._interface||B.contextualKeyword===F._opaque||B.contextualKeyword===F._enum))return!1;if(X(I.name))return B.contextualKeyword!==F._async;if(!X(I._default))return!1;let e=v4(),t=_4(),n=t.type===I.name&&t.contextualKeyword===F._from;if(t.type===I.comma)return!0;if(n){let t=V.charCodeAt(y4(e+4));return t===L.quotationMark||t===L.apostrophe}return!1}function fT(){Y(I.comma)&&gT()}function pT(){g2(F._from)&&(a9(),CT()),S2()}function mT(){U(I.star),H(F._as)&&(K(),B.tokens[B.tokens.length-1].type=I._as,$(),fT()),pT()}function hT(){return R&&h5()||z&&(H(F._type)||H(F._interface)||H(F._opaque)||H(F._enum))||B.type===I._var||B.type===I._const||B.type===I._let||B.type===I._function||B.type===I._class||H(F._async)||X(I.at)}function gT(){let e=!0;for(U(I.braceL);!Y(I.braceR)&&!B.error;){if(e)e=!1;else if(U(I.comma),Y(I.braceR))break;_T()}}function _T(){R?b5():($(),B.tokens[B.tokens.length-1].identifierRole=G.ExportAccess,g2(F._as)&&$())}function vT(){let e=B.snapshot();return _2(F._module),g2(F._from)?H(F._from)?(B.restoreFromSnapshot(e),!0):(B.restoreFromSnapshot(e),!1):X(I.comma)?(B.restoreFromSnapshot(e),!1):(B.restoreFromSnapshot(e),!0)}function yT(){if(R&&X(I.name)&&h4()===I.eq)s5();else{if(R&&H(F._type)){let e=_4();if(e.type===I.name&&e.contextualKeyword!==F._from){if(_2(F._type),h4()===I.eq){s5();return}}else(e.type===I.star||e.type===I.braceL)&&_2(F._type)}X(I.string)||(H(F._module)&&vT()&&K(),xT(),_2(F._from)),a9(),CT(),S2()}}function bT(){t8()}function xT(){z&&_C();let e=!0;if(!(X(I.name)&&(bT(),!Y(I.comma)))){if(X(I.star))K(),_2(F._as),bT();else for(U(I.braceL);!Y(I.braceR)&&!B.error;){if(e)e=!1;else if(Y(I.colon)&&W(`ES2015 named imports do not destructure. Use another statement for destructuring after the import.`),U(I.comma),Y(I.braceR))break;ST()}}}function ST(){R?y5():z?vC():(t8(),H(F._as)&&(B.tokens[B.tokens.length-1].identifierRole=G.ImportAccess,K(),t8()))}function CT(){(X(I._with)||H(F._assert)&&!y2())&&(K(),h9(!1,!1))}function wT(){return B.pos===0&&V.charCodeAt(0)===L.numberSign&&V.charCodeAt(1)===L.exclamationMark&&C4(2),x4(),function(){if(yw(I.eof),B.scopes.push(new a2(0,B.tokens.length,!0)),B.scopeDepth!==0)throw Error(`Invalid scope depth at end of file: ${B.scopeDepth}`);return new TT(B.tokens,B.scopes)}()}var TT=class{constructor(e,t){this.tokens=e,this.scopes=t}};function ET(e,t,n,r){if(r&&n)throw Error(`Cannot combine flow and typescript plugins.`);m2(e,t,n,r);let i=wT();if(B.error)throw d2(B.error);return i}function eE(e){let t=e.currentIndex(),n=0,r=e.currentToken();do{let i=e.tokens[t];if(i.isOptionalChainStart&&n++,i.isOptionalChainEnd&&n--,n+=i.numNullishCoalesceStarts,n-=i.numNullishCoalesceEnds,i.contextualKeyword===F._await&&i.identifierRole==null&&i.scopeDepth===r.scopeDepth)return!0;t+=1}while(n>0&&t<e.tokens.length);return!1}var tE=class e{__init(){this.resultCode=``}__init2(){this.resultMappings=Array(this.tokens.length)}__init3(){this.tokenIndex=0}constructor(t,n,r,i,a){this.code=t,this.tokens=n,this.isFlowEnabled=r,this.disableESTransforms=i,this.helperManager=a,e.prototype.__init.call(this),e.prototype.__init2.call(this),e.prototype.__init3.call(this)}snapshot(){return{resultCode:this.resultCode,tokenIndex:this.tokenIndex}}restoreToSnapshot(e){this.resultCode=e.resultCode,this.tokenIndex=e.tokenIndex}dangerouslyGetAndRemoveCodeSinceSnapshot(e){let t=this.resultCode.slice(e.resultCode.length);return this.resultCode=e.resultCode,t}reset(){this.resultCode=``,this.resultMappings=Array(this.tokens.length),this.tokenIndex=0}matchesContextualAtIndex(e,t){return this.matches1AtIndex(e,I.name)&&this.tokens[e].contextualKeyword===t}identifierNameAtIndex(e){return this.identifierNameForToken(this.tokens[e])}identifierNameAtRelativeIndex(e){return this.identifierNameForToken(this.tokenAtRelativeIndex(e))}identifierName(){return this.identifierNameForToken(this.currentToken())}identifierNameForToken(e){return this.code.slice(e.start,e.end)}rawCodeForToken(e){return this.code.slice(e.start,e.end)}stringValueAtIndex(e){return this.stringValueForToken(this.tokens[e])}stringValue(){return this.stringValueForToken(this.currentToken())}stringValueForToken(e){return this.code.slice(e.start+1,e.end-1)}matches1AtIndex(e,t){return this.tokens[e].type===t}matches2AtIndex(e,t,n){return this.tokens[e].type===t&&this.tokens[e+1].type===n}matches3AtIndex(e,t,n,r){return this.tokens[e].type===t&&this.tokens[e+1].type===n&&this.tokens[e+2].type===r}matches1(e){return this.tokens[this.tokenIndex].type===e}matches2(e,t){return this.tokens[this.tokenIndex].type===e&&this.tokens[this.tokenIndex+1].type===t}matches3(e,t,n){return this.tokens[this.tokenIndex].type===e&&this.tokens[this.tokenIndex+1].type===t&&this.tokens[this.tokenIndex+2].type===n}matches4(e,t,n,r){return this.tokens[this.tokenIndex].type===e&&this.tokens[this.tokenIndex+1].type===t&&this.tokens[this.tokenIndex+2].type===n&&this.tokens[this.tokenIndex+3].type===r}matches5(e,t,n,r,i){return this.tokens[this.tokenIndex].type===e&&this.tokens[this.tokenIndex+1].type===t&&this.tokens[this.tokenIndex+2].type===n&&this.tokens[this.tokenIndex+3].type===r&&this.tokens[this.tokenIndex+4].type===i}matchesContextual(e){return this.matchesContextualAtIndex(this.tokenIndex,e)}matchesContextIdAndLabel(e,t){return this.matches1(e)&&this.currentToken().contextId===t}previousWhitespaceAndComments(){let e=this.code.slice(this.tokenIndex>0?this.tokens[this.tokenIndex-1].end:0,this.tokenIndex<this.tokens.length?this.tokens[this.tokenIndex].start:this.code.length);return this.isFlowEnabled&&(e=e.replace(/@flow/g,``)),e}replaceToken(e){this.resultCode+=this.previousWhitespaceAndComments(),this.appendTokenPrefix(),this.resultMappings[this.tokenIndex]=this.resultCode.length,this.resultCode+=e,this.appendTokenSuffix(),this.tokenIndex++}replaceTokenTrimmingLeftWhitespace(e){this.resultCode+=this.previousWhitespaceAndComments().replace(/[^\r\n]/g,``),this.appendTokenPrefix(),this.resultMappings[this.tokenIndex]=this.resultCode.length,this.resultCode+=e,this.appendTokenSuffix(),this.tokenIndex++}removeInitialToken(){this.replaceToken(``)}removeToken(){this.replaceTokenTrimmingLeftWhitespace(``)}removeBalancedCode(){let e=0;for(;!this.isAtEnd();){if(this.matches1(I.braceL))e++;else if(this.matches1(I.braceR)){if(e===0)return;e--}this.removeToken()}}copyExpectedToken(e){if(this.tokens[this.tokenIndex].type!==e)throw Error(`Expected token ${e}`);this.copyToken()}copyToken(){this.resultCode+=this.previousWhitespaceAndComments(),this.appendTokenPrefix(),this.resultMappings[this.tokenIndex]=this.resultCode.length,this.resultCode+=this.code.slice(this.tokens[this.tokenIndex].start,this.tokens[this.tokenIndex].end),this.appendTokenSuffix(),this.tokenIndex++}copyTokenWithPrefix(e){this.resultCode+=this.previousWhitespaceAndComments(),this.appendTokenPrefix(),this.resultCode+=e,this.resultMappings[this.tokenIndex]=this.resultCode.length,this.resultCode+=this.code.slice(this.tokens[this.tokenIndex].start,this.tokens[this.tokenIndex].end),this.appendTokenSuffix(),this.tokenIndex++}appendTokenPrefix(){let e=this.currentToken();if((e.numNullishCoalesceStarts||e.isOptionalChainStart)&&(e.isAsyncOperation=eE(this)),!this.disableESTransforms){if(e.numNullishCoalesceStarts)for(let t=0;t<e.numNullishCoalesceStarts;t++)e.isAsyncOperation?(this.resultCode+=`await `,this.resultCode+=this.helperManager.getHelperName(`asyncNullishCoalesce`)):this.resultCode+=this.helperManager.getHelperName(`nullishCoalesce`),this.resultCode+=`(`;e.isOptionalChainStart&&(e.isAsyncOperation&&(this.resultCode+=`await `),this.tokenIndex>0&&this.tokenAtRelativeIndex(-1).type===I._delete?e.isAsyncOperation?this.resultCode+=this.helperManager.getHelperName(`asyncOptionalChainDelete`):this.resultCode+=this.helperManager.getHelperName(`optionalChainDelete`):e.isAsyncOperation?this.resultCode+=this.helperManager.getHelperName(`asyncOptionalChain`):this.resultCode+=this.helperManager.getHelperName(`optionalChain`),this.resultCode+=`([`)}}appendTokenSuffix(){let e=this.currentToken();if(e.isOptionalChainEnd&&!this.disableESTransforms&&(this.resultCode+=`])`),e.numNullishCoalesceEnds&&!this.disableESTransforms)for(let t=0;t<e.numNullishCoalesceEnds;t++)this.resultCode+=`))`}appendCode(e){this.resultCode+=e}currentToken(){return this.tokens[this.tokenIndex]}currentTokenCode(){let e=this.currentToken();return this.code.slice(e.start,e.end)}tokenAtRelativeIndex(e){return this.tokens[this.tokenIndex+e]}currentIndex(){return this.tokenIndex}nextToken(){if(this.tokenIndex===this.tokens.length)throw Error(`Unexpectedly reached end of input.`);this.tokenIndex++}previousToken(){this.tokenIndex--}finish(){if(this.tokenIndex!==this.tokens.length)throw Error(`Tried to finish processing tokens before reaching the end.`);return this.resultCode+=this.previousWhitespaceAndComments(),{code:this.resultCode,mappings:this.resultMappings}}isAtEnd(){return this.tokenIndex===this.tokens.length}};function nE(e,t,n,r){let i=t.snapshot(),a=iE(t),o=[],s=[],c=[],l=null,u=[],d=[],f=t.currentToken().contextId;if(f==null)throw Error(`Expected non-null class context ID on class open-brace.`);for(t.nextToken();!t.matchesContextIdAndLabel(I.braceR,f);)if(t.matchesContextual(F._constructor)&&!t.currentToken().isType)({constructorInitializerStatements:o,constructorInsertPos:l}=aE(t));else if(t.matches1(I.semi))r||d.push({start:t.currentIndex(),end:t.currentIndex()+1}),t.nextToken();else if(t.currentToken().isType)t.nextToken();else{let i=t.currentIndex(),a=!1,p=!1,m=!1;for(;oE(t.currentToken());)t.matches1(I._static)&&(a=!0),t.matches1(I.hash)&&(p=!0),(t.matches1(I._declare)||t.matches1(I._abstract))&&(m=!0),t.nextToken();if(a&&t.matches1(I.braceL)||p){rE(t,f);continue}if(t.matchesContextual(F._constructor)&&!t.currentToken().isType){({constructorInitializerStatements:o,constructorInsertPos:l}=aE(t));continue}let h=t.currentIndex();if(sE(t),t.matches1(I.lessThan)||t.matches1(I.parenL)){rE(t,f);continue}for(;t.currentToken().isType;)t.nextToken();if(t.matches1(I.eq)){let r=t.currentIndex(),i=t.currentToken().rhsEndIndex,o;if(i==null)throw Error(`Expected rhsEndIndex on class field assignment.`);for(t.nextToken();t.currentIndex()<i;)e.processToken();a?(o=n.claimFreeName(`__initStatic`),c.push(o)):(o=n.claimFreeName(`__init`),s.push(o)),u.push({initializerName:o,equalsIndex:r,start:h,end:t.currentIndex()})}else(!r||m)&&d.push({start:i,end:t.currentIndex()})}return t.restoreToSnapshot(i),r?{headerInfo:a,constructorInitializerStatements:o,instanceInitializerNames:[],staticInitializerNames:[],constructorInsertPos:l,fields:[],rangesToRemove:d}:{headerInfo:a,constructorInitializerStatements:o,instanceInitializerNames:s,staticInitializerNames:c,constructorInsertPos:l,fields:u,rangesToRemove:d}}function rE(e,t){for(e.nextToken();e.currentToken().contextId!==t;)e.nextToken();for(;oE(e.tokenAtRelativeIndex(-1));)e.previousToken()}function iE(e){let t=e.currentToken(),n=t.contextId;if(n==null)throw Error(`Expected context ID on class token.`);let r=t.isExpression;if(r==null)throw Error(`Expected isExpression on class token.`);let i=null,a=!1;for(e.nextToken(),e.matches1(I.name)&&(i=e.identifierName());!e.matchesContextIdAndLabel(I.braceL,n);)e.matches1(I._extends)&&!e.currentToken().isType&&(a=!0),e.nextToken();return{isExpression:r,className:i,hasSuperclass:a}}function aE(e){let t=[];e.nextToken();let n=e.currentToken().contextId;if(n==null)throw Error(`Expected context ID on open-paren starting constructor params.`);for(;!e.matchesContextIdAndLabel(I.parenR,n);)if(e.currentToken().contextId===n){if(e.nextToken(),oE(e.currentToken())){for(e.nextToken();oE(e.currentToken());)e.nextToken();let n=e.currentToken();if(n.type!==I.name)throw Error(`Expected identifier after access modifiers in constructor arg.`);let r=e.identifierNameForToken(n);t.push(`this.${r} = ${r}`)}}else e.nextToken();for(e.nextToken();e.currentToken().isType;)e.nextToken();let r=e.currentIndex(),i=!1;for(;!e.matchesContextIdAndLabel(I.braceR,n);){if(!i&&e.matches2(I._super,I.parenL)){e.nextToken();let t=e.currentToken().contextId;if(t==null)throw Error(`Expected a context ID on the super call`);for(;!e.matchesContextIdAndLabel(I.parenR,t);)e.nextToken();r=e.currentIndex(),i=!0}e.nextToken()}return e.nextToken(),{constructorInitializerStatements:t,constructorInsertPos:r}}function oE(e){return[I._async,I._get,I._set,I.plus,I.minus,I._readonly,I._static,I._public,I._private,I._protected,I._override,I._abstract,I.star,I._declare,I.hash].includes(e.type)}function sE(e){if(e.matches1(I.bracketL)){let t=e.currentToken().contextId;if(t==null)throw Error(`Expected class context ID on computed name open bracket.`);for(;!e.matchesContextIdAndLabel(I.bracketR,t);)e.nextToken();e.nextToken()}else e.nextToken()}function cE(e){if(e.removeInitialToken(),e.removeToken(),e.removeToken(),e.removeToken(),e.matches1(I.parenL))e.removeToken(),e.removeToken(),e.removeToken();else for(;e.matches1(I.dot);)e.removeToken(),e.removeToken()}var lE={typeDeclarations:new Set,valueDeclarations:new Set};function uE(e){let t=new Set,n=new Set;for(let r=0;r<e.tokens.length;r++){let i=e.tokens[r];i.type===I.name&&s4(i)&&(i.isType?t.add(e.identifierNameForToken(i)):n.add(e.identifierNameForToken(i)))}return{typeDeclarations:t,valueDeclarations:n}}function dE(e){let t=e.currentIndex();for(;!e.matches1AtIndex(t,I.braceR);)t++;return e.matchesContextualAtIndex(t+1,F._from)&&e.matches1AtIndex(t+2,I.string)}function fE(e){(e.matches2(I._with,I.braceL)||e.matches2(I.name,I.braceL)&&e.matchesContextual(F._assert))&&(e.removeToken(),e.removeToken(),e.removeBalancedCode(),e.removeToken())}function pE(e,t,n,r){if(!e||t)return!1;let i=n.currentToken();if(i.rhsEndIndex==null)throw Error(`Expected non-null rhsEndIndex on export token.`);let a=i.rhsEndIndex-n.currentIndex();if(a!==3&&!(a===4&&n.matches1AtIndex(i.rhsEndIndex-1,I.semi)))return!1;let o=n.tokenAtRelativeIndex(2);if(o.type!==I.name)return!1;let s=n.identifierNameForToken(o);return r.typeDeclarations.has(s)&&!r.valueDeclarations.has(s)}var mE=class e extends S3{__init(){this.hadExport=!1}__init2(){this.hadNamedExport=!1}__init3(){this.hadDefaultExport=!1}constructor(t,n,r,i,a,o,s,c,l,u,d,f){super(),this.rootTransformer=t,this.tokens=n,this.importProcessor=r,this.nameManager=i,this.helperManager=a,this.reactHotLoaderTransformer=o,this.enableLegacyBabel5ModuleInterop=s,this.enableLegacyTypeScriptModuleInterop=c,this.isTypeScriptTransformEnabled=l,this.isFlowTransformEnabled=u,this.preserveDynamicImport=d,this.keepUnusedImports=f,e.prototype.__init.call(this),e.prototype.__init2.call(this),e.prototype.__init3.call(this),this.declarationInfo=l?uE(n):lE}getPrefixCode(){let e=``;return this.hadExport&&(e+=`Object.defineProperty(exports, "__esModule", {value: true});`),e}getSuffixCode(){return this.enableLegacyBabel5ModuleInterop&&this.hadDefaultExport&&!this.hadNamedExport?`
module.exports = exports.default;
`:``}process(){return this.tokens.matches3(I._import,I.name,I.eq)?this.processImportEquals():this.tokens.matches1(I._import)?(this.processImport(),!0):this.tokens.matches2(I._export,I.eq)?(this.tokens.replaceToken(`module.exports`),!0):this.tokens.matches1(I._export)&&!this.tokens.currentToken().isType?(this.hadExport=!0,this.processExport()):this.tokens.matches2(I.name,I.postIncDec)&&this.processPostIncDec()?!0:this.tokens.matches1(I.name)||this.tokens.matches1(I.jsxName)?this.processIdentifier():this.tokens.matches1(I.eq)?this.processAssignment():this.tokens.matches1(I.assign)?this.processComplexAssignment():this.tokens.matches1(I.preIncDec)?this.processPreIncDec():!1}processImportEquals(){let e=this.tokens.identifierNameAtIndex(this.tokens.currentIndex()+1);return this.importProcessor.shouldAutomaticallyElideImportedName(e)?cE(this.tokens):this.tokens.replaceToken(`const`),!0}processImport(){if(this.tokens.matches2(I._import,I.parenL)){if(this.preserveDynamicImport){this.tokens.copyToken();return}let e=this.enableLegacyTypeScriptModuleInterop?``:`${this.helperManager.getHelperName(`interopRequireWildcard`)}(`;this.tokens.replaceToken(`Promise.resolve().then(() => ${e}require`);let t=this.tokens.currentToken().contextId;if(t==null)throw Error(`Expected context ID on dynamic import invocation.`);for(this.tokens.copyToken();!this.tokens.matchesContextIdAndLabel(I.parenR,t);)this.rootTransformer.processToken();this.tokens.replaceToken(e?`)))`:`))`)}else{if(this.removeImportAndDetectIfShouldElide())this.tokens.removeToken();else{let e=this.tokens.stringValue();this.tokens.replaceTokenTrimmingLeftWhitespace(this.importProcessor.claimImportCode(e)),this.tokens.appendCode(this.importProcessor.claimImportCode(e))}fE(this.tokens),this.tokens.matches1(I.semi)&&this.tokens.removeToken()}}removeImportAndDetectIfShouldElide(){if(this.tokens.removeInitialToken(),this.tokens.matchesContextual(F._type)&&!this.tokens.matches1AtIndex(this.tokens.currentIndex()+1,I.comma)&&!this.tokens.matchesContextualAtIndex(this.tokens.currentIndex()+1,F._from))return this.removeRemainingImport(),!0;if(this.tokens.matches1(I.name)||this.tokens.matches1(I.star))return this.removeRemainingImport(),!1;if(this.tokens.matches1(I.string))return!1;let e=!1,t=!1;for(;!this.tokens.matches1(I.string);)(!e&&this.tokens.matches1(I.braceL)||this.tokens.matches1(I.comma))&&(this.tokens.removeToken(),this.tokens.matches1(I.braceR)||(t=!0),this.tokens.matches2(I.name,I.comma)||this.tokens.matches2(I.name,I.braceR)||this.tokens.matches4(I.name,I.name,I.name,I.comma)||this.tokens.matches4(I.name,I.name,I.name,I.braceR))&&(e=!0),this.tokens.removeToken();return this.keepUnusedImports?!1:this.isTypeScriptTransformEnabled?!e:this.isFlowTransformEnabled?t&&!e:!1}removeRemainingImport(){for(;!this.tokens.matches1(I.string);)this.tokens.removeToken()}processIdentifier(){let e=this.tokens.currentToken();if(e.shadowsGlobal)return!1;if(e.identifierRole===G.ObjectShorthand)return this.processObjectShorthand();if(e.identifierRole!==G.Access)return!1;let t=this.importProcessor.getIdentifierReplacement(this.tokens.identifierNameForToken(e));if(!t)return!1;let n=this.tokens.currentIndex()+1;for(;n<this.tokens.tokens.length&&this.tokens.tokens[n].type===I.parenR;)n++;return this.tokens.tokens[n].type===I.parenL?this.tokens.tokenAtRelativeIndex(1).type===I.parenL&&this.tokens.tokenAtRelativeIndex(-1).type!==I._new?(this.tokens.replaceToken(`${t}.call(void 0, `),this.tokens.removeToken(),this.rootTransformer.processBalancedCode(),this.tokens.copyExpectedToken(I.parenR)):this.tokens.replaceToken(`(0, ${t})`):this.tokens.replaceToken(t),!0}processObjectShorthand(){let e=this.tokens.identifierName(),t=this.importProcessor.getIdentifierReplacement(e);return t?(this.tokens.replaceToken(`${e}: ${t}`),!0):!1}processExport(){if(this.tokens.matches2(I._export,I._enum)||this.tokens.matches3(I._export,I._const,I._enum))return this.hadNamedExport=!0,!1;if(this.tokens.matches2(I._export,I._default))return this.tokens.matches3(I._export,I._default,I._enum)?(this.hadDefaultExport=!0,!1):(this.processExportDefault(),!0);if(this.tokens.matches2(I._export,I.braceL))return this.processExportBindings(),!0;if(this.tokens.matches2(I._export,I.name)&&this.tokens.matchesContextualAtIndex(this.tokens.currentIndex()+1,F._type)){if(this.tokens.removeInitialToken(),this.tokens.removeToken(),this.tokens.matches1(I.braceL)){for(;!this.tokens.matches1(I.braceR);)this.tokens.removeToken();this.tokens.removeToken()}else this.tokens.removeToken(),this.tokens.matches1(I._as)&&(this.tokens.removeToken(),this.tokens.removeToken());return this.tokens.matchesContextual(F._from)&&this.tokens.matches1AtIndex(this.tokens.currentIndex()+1,I.string)&&(this.tokens.removeToken(),this.tokens.removeToken(),fE(this.tokens)),!0}if(this.hadNamedExport=!0,this.tokens.matches2(I._export,I._var)||this.tokens.matches2(I._export,I._let)||this.tokens.matches2(I._export,I._const))return this.processExportVar(),!0;if(this.tokens.matches2(I._export,I._function)||this.tokens.matches3(I._export,I.name,I._function))return this.processExportFunction(),!0;if(this.tokens.matches2(I._export,I._class)||this.tokens.matches3(I._export,I._abstract,I._class)||this.tokens.matches2(I._export,I.at))return this.processExportClass(),!0;if(this.tokens.matches2(I._export,I.star))return this.processExportStar(),!0;throw Error(`Unrecognized export syntax.`)}processAssignment(){let e=this.tokens.currentIndex(),t=this.tokens.tokens[e-1];if(t.isType||t.type!==I.name||t.shadowsGlobal||e>=2&&this.tokens.matches1AtIndex(e-2,I.dot)||e>=2&&[I._var,I._let,I._const].includes(this.tokens.tokens[e-2].type))return!1;let n=this.importProcessor.resolveExportBinding(this.tokens.identifierNameForToken(t));return n?(this.tokens.copyToken(),this.tokens.appendCode(` ${n} =`),!0):!1}processComplexAssignment(){let e=this.tokens.currentIndex(),t=this.tokens.tokens[e-1];if(t.type!==I.name||t.shadowsGlobal||e>=2&&this.tokens.matches1AtIndex(e-2,I.dot))return!1;let n=this.importProcessor.resolveExportBinding(this.tokens.identifierNameForToken(t));return n?(this.tokens.appendCode(` = ${n}`),this.tokens.copyToken(),!0):!1}processPreIncDec(){let e=this.tokens.currentIndex(),t=this.tokens.tokens[e+1];if(t.type!==I.name||t.shadowsGlobal||e+2<this.tokens.tokens.length&&(this.tokens.matches1AtIndex(e+2,I.dot)||this.tokens.matches1AtIndex(e+2,I.bracketL)||this.tokens.matches1AtIndex(e+2,I.parenL)))return!1;let n=this.tokens.identifierNameForToken(t),r=this.importProcessor.resolveExportBinding(n);return r?(this.tokens.appendCode(`${r} = `),this.tokens.copyToken(),!0):!1}processPostIncDec(){let e=this.tokens.currentIndex(),t=this.tokens.tokens[e],n=this.tokens.tokens[e+1];if(t.type!==I.name||t.shadowsGlobal||e>=1&&this.tokens.matches1AtIndex(e-1,I.dot))return!1;let r=this.tokens.identifierNameForToken(t),i=this.importProcessor.resolveExportBinding(r);if(!i)return!1;let a=this.tokens.rawCodeForToken(n),o=this.importProcessor.getIdentifierReplacement(r)||r;if(a===`++`)this.tokens.replaceToken(`(${o} = ${i} = ${o} + 1, ${o} - 1)`);else if(a===`--`)this.tokens.replaceToken(`(${o} = ${i} = ${o} - 1, ${o} + 1)`);else throw Error(`Unexpected operator: ${a}`);return this.tokens.removeToken(),!0}processExportDefault(){let e=!0;if(this.tokens.matches4(I._export,I._default,I._function,I.name)||this.tokens.matches5(I._export,I._default,I.name,I._function,I.name)&&this.tokens.matchesContextualAtIndex(this.tokens.currentIndex()+2,F._async)){this.tokens.removeInitialToken(),this.tokens.removeToken();let e=this.processNamedFunction();this.tokens.appendCode(` exports.default = ${e};`)}else if(this.tokens.matches4(I._export,I._default,I._class,I.name)||this.tokens.matches5(I._export,I._default,I._abstract,I._class,I.name)||this.tokens.matches3(I._export,I._default,I.at)){this.tokens.removeInitialToken(),this.tokens.removeToken(),this.copyDecorators(),this.tokens.matches1(I._abstract)&&this.tokens.removeToken();let e=this.rootTransformer.processNamedClass();this.tokens.appendCode(` exports.default = ${e};`)}else if(pE(this.isTypeScriptTransformEnabled,this.keepUnusedImports,this.tokens,this.declarationInfo))e=!1,this.tokens.removeInitialToken(),this.tokens.removeToken(),this.tokens.removeToken();else if(this.reactHotLoaderTransformer){let e=this.nameManager.claimFreeName(`_default`);this.tokens.replaceToken(`let ${e}; exports.`),this.tokens.copyToken(),this.tokens.appendCode(` = ${e} =`),this.reactHotLoaderTransformer.setExtractedDefaultExportName(e)}else this.tokens.replaceToken(`exports.`),this.tokens.copyToken(),this.tokens.appendCode(` =`);e&&(this.hadDefaultExport=!0)}copyDecorators(){for(;this.tokens.matches1(I.at);)if(this.tokens.copyToken(),this.tokens.matches1(I.parenL))this.tokens.copyExpectedToken(I.parenL),this.rootTransformer.processBalancedCode(),this.tokens.copyExpectedToken(I.parenR);else{for(this.tokens.copyExpectedToken(I.name);this.tokens.matches1(I.dot);)this.tokens.copyExpectedToken(I.dot),this.tokens.copyExpectedToken(I.name);this.tokens.matches1(I.parenL)&&(this.tokens.copyExpectedToken(I.parenL),this.rootTransformer.processBalancedCode(),this.tokens.copyExpectedToken(I.parenR))}}processExportVar(){this.isSimpleExportVar()?this.processSimpleExportVar():this.processComplexExportVar()}isSimpleExportVar(){let e=this.tokens.currentIndex();if(e++,e++,!this.tokens.matches1AtIndex(e,I.name))return!1;for(e++;e<this.tokens.tokens.length&&this.tokens.tokens[e].isType;)e++;return!!this.tokens.matches1AtIndex(e,I.eq)}processSimpleExportVar(){this.tokens.removeInitialToken(),this.tokens.copyToken();let e=this.tokens.identifierName();for(;!this.tokens.matches1(I.eq);)this.rootTransformer.processToken();let t=this.tokens.currentToken().rhsEndIndex;if(t==null)throw Error(`Expected = token with an end index.`);for(;this.tokens.currentIndex()<t;)this.rootTransformer.processToken();this.tokens.appendCode(`; exports.${e} = ${e}`)}processComplexExportVar(){this.tokens.removeInitialToken(),this.tokens.removeToken();let e=this.tokens.matches1(I.braceL);e&&this.tokens.appendCode(`(`);let t=0;for(;;)if(this.tokens.matches1(I.braceL)||this.tokens.matches1(I.dollarBraceL)||this.tokens.matches1(I.bracketL))t++,this.tokens.copyToken();else if(this.tokens.matches1(I.braceR)||this.tokens.matches1(I.bracketR))t--,this.tokens.copyToken();else if(t===0&&!this.tokens.matches1(I.name)&&!this.tokens.currentToken().isType)break;else if(this.tokens.matches1(I.eq)){let e=this.tokens.currentToken().rhsEndIndex;if(e==null)throw Error(`Expected = token with an end index.`);for(;this.tokens.currentIndex()<e;)this.rootTransformer.processToken()}else{let e=this.tokens.currentToken();if(a4(e)){let t=this.tokens.identifierName(),n=this.importProcessor.getIdentifierReplacement(t);if(n===null)throw Error(`Expected a replacement for ${t} in \`export var\` syntax.`);u4(e)&&(n=`${t}: ${n}`),this.tokens.replaceToken(n)}else this.rootTransformer.processToken()}if(e){let e=this.tokens.currentToken().rhsEndIndex;if(e==null)throw Error(`Expected = token with an end index.`);for(;this.tokens.currentIndex()<e;)this.rootTransformer.processToken();this.tokens.appendCode(`)`)}}processExportFunction(){this.tokens.replaceToken(``);let e=this.processNamedFunction();this.tokens.appendCode(` exports.${e} = ${e};`)}processNamedFunction(){if(this.tokens.matches1(I._function))this.tokens.copyToken();else if(this.tokens.matches2(I.name,I._function)){if(!this.tokens.matchesContextual(F._async))throw Error(`Expected async keyword in function export.`);this.tokens.copyToken(),this.tokens.copyToken()}if(this.tokens.matches1(I.star)&&this.tokens.copyToken(),!this.tokens.matches1(I.name))throw Error(`Expected identifier for exported function name.`);let e=this.tokens.identifierName();if(this.tokens.copyToken(),this.tokens.currentToken().isType)for(this.tokens.removeInitialToken();this.tokens.currentToken().isType;)this.tokens.removeToken();return this.tokens.copyExpectedToken(I.parenL),this.rootTransformer.processBalancedCode(),this.tokens.copyExpectedToken(I.parenR),this.rootTransformer.processPossibleTypeRange(),this.tokens.copyExpectedToken(I.braceL),this.rootTransformer.processBalancedCode(),this.tokens.copyExpectedToken(I.braceR),e}processExportClass(){this.tokens.removeInitialToken(),this.copyDecorators(),this.tokens.matches1(I._abstract)&&this.tokens.removeToken();let e=this.rootTransformer.processNamedClass();this.tokens.appendCode(` exports.${e} = ${e};`)}processExportBindings(){this.tokens.removeInitialToken(),this.tokens.removeToken();let e=dE(this.tokens),t=[];for(;;){if(this.tokens.matches1(I.braceR)){this.tokens.removeToken();break}let n=_3(this.tokens);for(;this.tokens.currentIndex()<n.endIndex;)this.tokens.removeToken();if(!(n.isType||!e&&this.shouldElideExportedIdentifier(n.leftName))){let e=n.rightName;e==="default"?this.hadDefaultExport=!0:this.hadNamedExport=!0;let r=n.leftName,i=this.importProcessor.getIdentifierReplacement(r);t.push(`exports.${e} = ${i||r};`)}if(this.tokens.matches1(I.braceR)){this.tokens.removeToken();break}if(this.tokens.matches2(I.comma,I.braceR)){this.tokens.removeToken(),this.tokens.removeToken();break}if(this.tokens.matches1(I.comma))this.tokens.removeToken();else throw Error(`Unexpected token: ${JSON.stringify(this.tokens.currentToken())}`)}if(this.tokens.matchesContextual(F._from)){this.tokens.removeToken();let e=this.tokens.stringValue();this.tokens.replaceTokenTrimmingLeftWhitespace(this.importProcessor.claimImportCode(e)),fE(this.tokens)}else this.tokens.appendCode(t.join(` `));this.tokens.matches1(I.semi)&&this.tokens.removeToken()}processExportStar(){for(this.tokens.removeInitialToken();!this.tokens.matches1(I.string);)this.tokens.removeToken();let e=this.tokens.stringValue();this.tokens.replaceTokenTrimmingLeftWhitespace(this.importProcessor.claimImportCode(e)),fE(this.tokens),this.tokens.matches1(I.semi)&&this.tokens.removeToken()}shouldElideExportedIdentifier(e){return this.isTypeScriptTransformEnabled&&!this.keepUnusedImports&&!this.declarationInfo.valueDeclarations.has(e)}},hE=class extends S3{constructor(e,t,n,r,i,a,o,s){super(),this.tokens=e,this.nameManager=t,this.helperManager=n,this.reactHotLoaderTransformer=r,this.isTypeScriptTransformEnabled=i,this.isFlowTransformEnabled=a,this.keepUnusedImports=o,this.nonTypeIdentifiers=i&&!o?i6(e,s):new Set,this.declarationInfo=i&&!o?uE(e):lE,this.injectCreateRequireForImportRequire=!!s.injectCreateRequireForImportRequire}process(){if(this.tokens.matches3(I._import,I.name,I.eq))return this.processImportEquals();if(this.tokens.matches4(I._import,I.name,I.name,I.eq)&&this.tokens.matchesContextualAtIndex(this.tokens.currentIndex()+1,F._type)){this.tokens.removeInitialToken();for(let e=0;e<7;e++)this.tokens.removeToken();return!0}if(this.tokens.matches2(I._export,I.eq))return this.tokens.replaceToken(`module.exports`),!0;if(this.tokens.matches5(I._export,I._import,I.name,I.name,I.eq)&&this.tokens.matchesContextualAtIndex(this.tokens.currentIndex()+2,F._type)){this.tokens.removeInitialToken();for(let e=0;e<8;e++)this.tokens.removeToken();return!0}if(this.tokens.matches1(I._import))return this.processImport();if(this.tokens.matches2(I._export,I._default))return this.processExportDefault();if(this.tokens.matches2(I._export,I.braceL))return this.processNamedExports();if(this.tokens.matches2(I._export,I.name)&&this.tokens.matchesContextualAtIndex(this.tokens.currentIndex()+1,F._type)){if(this.tokens.removeInitialToken(),this.tokens.removeToken(),this.tokens.matches1(I.braceL)){for(;!this.tokens.matches1(I.braceR);)this.tokens.removeToken();this.tokens.removeToken()}else this.tokens.removeToken(),this.tokens.matches1(I._as)&&(this.tokens.removeToken(),this.tokens.removeToken());return this.tokens.matchesContextual(F._from)&&this.tokens.matches1AtIndex(this.tokens.currentIndex()+1,I.string)&&(this.tokens.removeToken(),this.tokens.removeToken(),fE(this.tokens)),!0}return!1}processImportEquals(){let e=this.tokens.identifierNameAtIndex(this.tokens.currentIndex()+1);return this.shouldAutomaticallyElideImportedName(e)?cE(this.tokens):this.injectCreateRequireForImportRequire?(this.tokens.replaceToken(`const`),this.tokens.copyToken(),this.tokens.copyToken(),this.tokens.replaceToken(this.helperManager.getHelperName(`require`))):this.tokens.replaceToken(`const`),!0}processImport(){if(this.tokens.matches2(I._import,I.parenL))return!1;let e=this.tokens.snapshot();if(this.removeImportTypeBindings()){for(this.tokens.restoreToSnapshot(e);!this.tokens.matches1(I.string);)this.tokens.removeToken();this.tokens.removeToken(),fE(this.tokens),this.tokens.matches1(I.semi)&&this.tokens.removeToken()}return!0}removeImportTypeBindings(){if(this.tokens.copyExpectedToken(I._import),this.tokens.matchesContextual(F._type)&&!this.tokens.matches1AtIndex(this.tokens.currentIndex()+1,I.comma)&&!this.tokens.matchesContextualAtIndex(this.tokens.currentIndex()+1,F._from))return!0;if(this.tokens.matches1(I.string))return this.tokens.copyToken(),!1;this.tokens.matchesContextual(F._module)&&this.tokens.matchesContextualAtIndex(this.tokens.currentIndex()+2,F._from)&&this.tokens.copyToken();let e=!1,t=!1,n=!1;if(this.tokens.matches1(I.name)&&(this.shouldAutomaticallyElideImportedName(this.tokens.identifierName())?(this.tokens.removeToken(),this.tokens.matches1(I.comma)&&this.tokens.removeToken()):(e=!0,this.tokens.copyToken(),this.tokens.matches1(I.comma)&&(n=!0,this.tokens.removeToken()))),this.tokens.matches1(I.star))this.shouldAutomaticallyElideImportedName(this.tokens.identifierNameAtRelativeIndex(2))?(this.tokens.removeToken(),this.tokens.removeToken(),this.tokens.removeToken()):(n&&this.tokens.appendCode(`,`),e=!0,this.tokens.copyExpectedToken(I.star),this.tokens.copyExpectedToken(I.name),this.tokens.copyExpectedToken(I.name));else if(this.tokens.matches1(I.braceL)){for(n&&this.tokens.appendCode(`,`),this.tokens.copyToken();!this.tokens.matches1(I.braceR);){t=!0;let n=_3(this.tokens);if(n.isType||this.shouldAutomaticallyElideImportedName(n.rightName)){for(;this.tokens.currentIndex()<n.endIndex;)this.tokens.removeToken();this.tokens.matches1(I.comma)&&this.tokens.removeToken()}else{for(e=!0;this.tokens.currentIndex()<n.endIndex;)this.tokens.copyToken();this.tokens.matches1(I.comma)&&this.tokens.copyToken()}}this.tokens.copyExpectedToken(I.braceR)}return this.keepUnusedImports?!1:this.isTypeScriptTransformEnabled?!e:this.isFlowTransformEnabled?t&&!e:!1}shouldAutomaticallyElideImportedName(e){return this.isTypeScriptTransformEnabled&&!this.keepUnusedImports&&!this.nonTypeIdentifiers.has(e)}processExportDefault(){if(pE(this.isTypeScriptTransformEnabled,this.keepUnusedImports,this.tokens,this.declarationInfo))return this.tokens.removeInitialToken(),this.tokens.removeToken(),this.tokens.removeToken(),!0;if(!(this.tokens.matches4(I._export,I._default,I._function,I.name)||this.tokens.matches5(I._export,I._default,I.name,I._function,I.name)&&this.tokens.matchesContextualAtIndex(this.tokens.currentIndex()+2,F._async)||this.tokens.matches4(I._export,I._default,I._class,I.name)||this.tokens.matches5(I._export,I._default,I._abstract,I._class,I.name))&&this.reactHotLoaderTransformer){let e=this.nameManager.claimFreeName(`_default`);return this.tokens.replaceToken(`let ${e}; export`),this.tokens.copyToken(),this.tokens.appendCode(` ${e} =`),this.reactHotLoaderTransformer.setExtractedDefaultExportName(e),!0}return!1}processNamedExports(){if(!this.isTypeScriptTransformEnabled)return!1;this.tokens.copyExpectedToken(I._export),this.tokens.copyExpectedToken(I.braceL);let e=dE(this.tokens),t=!1;for(;!this.tokens.matches1(I.braceR);){let n=_3(this.tokens);if(n.isType||!e&&this.shouldElideExportedName(n.leftName)){for(;this.tokens.currentIndex()<n.endIndex;)this.tokens.removeToken();this.tokens.matches1(I.comma)&&this.tokens.removeToken()}else{for(t=!0;this.tokens.currentIndex()<n.endIndex;)this.tokens.copyToken();this.tokens.matches1(I.comma)&&this.tokens.copyToken()}}return this.tokens.copyExpectedToken(I.braceR),!this.keepUnusedImports&&e&&!t&&(this.tokens.removeToken(),this.tokens.removeToken(),fE(this.tokens)),!0}shouldElideExportedName(e){return this.isTypeScriptTransformEnabled&&!this.keepUnusedImports&&this.declarationInfo.typeDeclarations.has(e)&&!this.declarationInfo.valueDeclarations.has(e)}},gE=class extends S3{constructor(e,t,n){super(),this.rootTransformer=e,this.tokens=t,this.isImportsTransformEnabled=n}process(){return this.rootTransformer.processPossibleArrowParamEnd()||this.rootTransformer.processPossibleAsyncArrowWithTypeParams()||this.rootTransformer.processPossibleTypeRange()?!0:this.tokens.matches1(I._enum)?(this.processEnum(),!0):this.tokens.matches2(I._export,I._enum)?(this.processNamedExportEnum(),!0):this.tokens.matches3(I._export,I._default,I._enum)?(this.processDefaultExportEnum(),!0):!1}processNamedExportEnum(){if(this.isImportsTransformEnabled){this.tokens.removeInitialToken();let e=this.tokens.identifierNameAtRelativeIndex(1);this.processEnum(),this.tokens.appendCode(` exports.${e} = ${e};`)}else this.tokens.copyToken(),this.processEnum()}processDefaultExportEnum(){this.tokens.removeInitialToken(),this.tokens.removeToken();let e=this.tokens.identifierNameAtRelativeIndex(1);this.processEnum(),this.isImportsTransformEnabled?this.tokens.appendCode(` exports.default = ${e};`):this.tokens.appendCode(` export default ${e};`)}processEnum(){this.tokens.replaceToken(`const`),this.tokens.copyExpectedToken(I.name);let e=!1;this.tokens.matchesContextual(F._of)&&(this.tokens.removeToken(),e=this.tokens.matchesContextual(F._symbol),this.tokens.removeToken());let t=this.tokens.matches3(I.braceL,I.name,I.eq);this.tokens.appendCode(` = require("flow-enums-runtime")`);let n=!e&&!t;for(this.tokens.replaceTokenTrimmingLeftWhitespace(n?`.Mirrored([`:`({`);!this.tokens.matches1(I.braceR);){if(this.tokens.matches1(I.ellipsis)){this.tokens.removeToken();break}this.processEnumElement(e,t),this.tokens.matches1(I.comma)&&this.tokens.copyToken()}this.tokens.replaceToken(n?`]);`:`});`)}processEnumElement(e,t){if(e){let e=this.tokens.identifierName();this.tokens.copyToken(),this.tokens.appendCode(`: Symbol("${e}")`)}else t?(this.tokens.copyToken(),this.tokens.replaceTokenTrimmingLeftWhitespace(`:`),this.tokens.copyToken()):this.tokens.replaceToken(`"${this.tokens.identifierName()}"`)}};function _E(e){let t,n=e[0],r=1;for(;r<e.length;){let i=e[r],a=e[r+1];if(r+=2,(i===`optionalAccess`||i===`optionalCall`)&&n==null)return;i===`access`||i===`optionalAccess`?(t=n,n=a(n)):(i===`call`||i===`optionalCall`)&&(n=a((...e)=>n.call(t,...e)),t=void 0)}return n}var vE=`jest`,yE=[`mock`,`unmock`,`enableAutomock`,`disableAutomock`],bE=class e extends S3{__init(){this.hoistedFunctionNames=[]}constructor(t,n,r,i){super(),this.rootTransformer=t,this.tokens=n,this.nameManager=r,this.importProcessor=i,e.prototype.__init.call(this)}process(){return this.tokens.currentToken().scopeDepth===0&&this.tokens.matches4(I.name,I.dot,I.name,I.parenL)&&this.tokens.identifierName()===vE?!_E([this,`access`,e=>e.importProcessor,`optionalAccess`,e=>e.getGlobalNames,`call`,e=>e(),`optionalAccess`,e=>e.has,`call`,e=>e(vE)])&&this.extractHoistedCalls():!1}getHoistedCode(){return this.hoistedFunctionNames.length>0?this.hoistedFunctionNames.map(e=>`${e}();`).join(``):``}extractHoistedCalls(){this.tokens.removeToken();let e=!1;for(;this.tokens.matches3(I.dot,I.name,I.parenL);){let t=this.tokens.identifierNameAtIndex(this.tokens.currentIndex()+1);if(yE.includes(t)){let t=this.nameManager.claimFreeName(`__jestHoist`);this.hoistedFunctionNames.push(t),this.tokens.replaceToken(`function ${t}(){${vE}.`),this.tokens.copyToken(),this.tokens.copyToken(),this.rootTransformer.processBalancedCode(),this.tokens.copyExpectedToken(I.parenR),this.tokens.appendCode(`;}`),e=!1}else e?this.tokens.copyToken():this.tokens.replaceToken(`${vE}.`),this.tokens.copyToken(),this.tokens.copyToken(),this.rootTransformer.processBalancedCode(),this.tokens.copyExpectedToken(I.parenR),e=!0}return!0}},xE=class extends S3{constructor(e){super(),this.tokens=e}process(){if(this.tokens.matches1(I.num)){let e=this.tokens.currentTokenCode();if(e.includes(`_`))return this.tokens.replaceToken(e.replace(/_/g,``)),!0}return!1}},SE=class extends S3{constructor(e,t){super(),this.tokens=e,this.nameManager=t}process(){return this.tokens.matches2(I._catch,I.braceL)?(this.tokens.copyToken(),this.tokens.appendCode(` (${this.nameManager.claimFreeName(`e`)})`),!0):!1}},CE=class extends S3{constructor(e,t){super(),this.tokens=e,this.nameManager=t}process(){if(this.tokens.matches1(I.nullishCoalescing)){let e=this.tokens.currentToken();return this.tokens.tokens[e.nullishStartIndex].isAsyncOperation?this.tokens.replaceTokenTrimmingLeftWhitespace(`, async () => (`):this.tokens.replaceTokenTrimmingLeftWhitespace(`, () => (`),!0}if(this.tokens.matches1(I._delete)&&this.tokens.tokenAtRelativeIndex(1).isOptionalChainStart)return this.tokens.removeInitialToken(),!0;let e=this.tokens.currentToken().subscriptStartIndex;if(e!=null&&this.tokens.tokens[e].isOptionalChainStart&&this.tokens.tokenAtRelativeIndex(-1).type!==I._super){let t=this.nameManager.claimFreeName(`_`),n;if(n=e>0&&this.tokens.matches1AtIndex(e-1,I._delete)&&this.isLastSubscriptInChain()?`${t} => delete ${t}`:`${t} => ${t}`,this.tokens.tokens[e].isAsyncOperation&&(n=`async ${n}`),this.tokens.matches2(I.questionDot,I.parenL)||this.tokens.matches2(I.questionDot,I.lessThan))this.justSkippedSuper()&&this.tokens.appendCode(`.bind(this)`),this.tokens.replaceTokenTrimmingLeftWhitespace(`, 'optionalCall', ${n}`);else if(this.tokens.matches2(I.questionDot,I.bracketL))this.tokens.replaceTokenTrimmingLeftWhitespace(`, 'optionalAccess', ${n}`);else if(this.tokens.matches1(I.questionDot))this.tokens.replaceTokenTrimmingLeftWhitespace(`, 'optionalAccess', ${n}.`);else if(this.tokens.matches1(I.dot))this.tokens.replaceTokenTrimmingLeftWhitespace(`, 'access', ${n}.`);else if(this.tokens.matches1(I.bracketL))this.tokens.replaceTokenTrimmingLeftWhitespace(`, 'access', ${n}[`);else if(this.tokens.matches1(I.parenL))this.justSkippedSuper()&&this.tokens.appendCode(`.bind(this)`),this.tokens.replaceTokenTrimmingLeftWhitespace(`, 'call', ${n}(`);else throw Error(`Unexpected subscript operator in optional chain.`);return!0}return!1}isLastSubscriptInChain(){let e=0;for(let t=this.tokens.currentIndex()+1;;t++){if(t>=this.tokens.tokens.length)throw Error(`Reached the end of the code while finding the end of the access chain.`);if(this.tokens.tokens[t].isOptionalChainStart?e++:this.tokens.tokens[t].isOptionalChainEnd&&e--,e<0)return!0;if(e===0&&this.tokens.tokens[t].subscriptStartIndex!=null)return!1}}justSkippedSuper(){let e=0,t=this.tokens.currentIndex()-1;for(;;){if(t<0)throw Error(`Reached the start of the code while finding the start of the access chain.`);if(this.tokens.tokens[t].isOptionalChainStart?e--:this.tokens.tokens[t].isOptionalChainEnd&&e++,e<0)return!1;if(e===0&&this.tokens.tokens[t].subscriptStartIndex!=null)return this.tokens.tokens[t-1].type===I._super;t--}}},wE=class extends S3{constructor(e,t,n,r){super(),this.rootTransformer=e,this.tokens=t,this.importProcessor=n,this.options=r}process(){let e=this.tokens.currentIndex();if(this.tokens.identifierName()===`createReactClass`){let t=this.importProcessor&&this.importProcessor.getIdentifierReplacement(`createReactClass`);return t?this.tokens.replaceToken(`(0, ${t})`):this.tokens.copyToken(),this.tryProcessCreateClassCall(e),!0}if(this.tokens.matches3(I.name,I.dot,I.name)&&this.tokens.identifierName()===`React`&&this.tokens.identifierNameAtIndex(this.tokens.currentIndex()+2)===`createClass`){let t=this.importProcessor&&this.importProcessor.getIdentifierReplacement(`React`)||`React`;return t?(this.tokens.replaceToken(t),this.tokens.copyToken(),this.tokens.copyToken()):(this.tokens.copyToken(),this.tokens.copyToken(),this.tokens.copyToken()),this.tryProcessCreateClassCall(e),!0}return!1}tryProcessCreateClassCall(e){let t=this.findDisplayName(e);t&&this.classNeedsDisplayName()&&(this.tokens.copyExpectedToken(I.parenL),this.tokens.copyExpectedToken(I.braceL),this.tokens.appendCode(`displayName: '${t}',`),this.rootTransformer.processBalancedCode(),this.tokens.copyExpectedToken(I.braceR),this.tokens.copyExpectedToken(I.parenR))}findDisplayName(e){return e<2?null:this.tokens.matches2AtIndex(e-2,I.name,I.eq)||e>=2&&this.tokens.tokens[e-2].identifierRole===G.ObjectKey?this.tokens.identifierNameAtIndex(e-2):this.tokens.matches2AtIndex(e-2,I._export,I._default)?this.getDisplayNameFromFilename():null}getDisplayNameFromFilename(){let e=(this.options.filePath||`unknown`).split(`/`),t=e[e.length-1],n=t.lastIndexOf(`.`),r=n===-1?t:t.slice(0,n);return r===`index`&&e[e.length-2]?e[e.length-2]:r}classNeedsDisplayName(){let e=this.tokens.currentIndex();if(!this.tokens.matches2(I.parenL,I.braceL))return!1;let t=e+1,n=this.tokens.tokens[t].contextId;if(n==null)throw Error(`Expected non-null context ID on object open-brace.`);for(;e<this.tokens.tokens.length;e++){let t=this.tokens.tokens[e];if(t.type===I.braceR&&t.contextId===n){e++;break}if(this.tokens.identifierNameAtIndex(e)===`displayName`&&this.tokens.tokens[e].identifierRole===G.ObjectKey&&t.contextId===n)return!1}if(e===this.tokens.tokens.length)throw Error(`Unexpected end of input when processing React class.`);return this.tokens.matches1AtIndex(e,I.parenR)||this.tokens.matches2AtIndex(e,I.comma,I.parenR)}},TE=class e extends S3{__init(){this.extractedDefaultExportName=null}constructor(t,n){super(),this.tokens=t,this.filePath=n,e.prototype.__init.call(this)}setExtractedDefaultExportName(e){this.extractedDefaultExportName=e}getPrefixCode(){return`
      (function () {
        var enterModule = require('react-hot-loader').enterModule;
        enterModule && enterModule(module);
      })();`.replace(/\s+/g,` `).trim()}getSuffixCode(){let e=new Set;for(let t of this.tokens.tokens)!t.isType&&s4(t)&&t.identifierRole!==G.ImportDeclaration&&e.add(this.tokens.identifierNameForToken(t));let t=Array.from(e).map(e=>({variableName:e,uniqueLocalName:e}));return this.extractedDefaultExportName&&t.push({variableName:this.extractedDefaultExportName,uniqueLocalName:`default`}),`
;(function () {
  var reactHotLoader = require('react-hot-loader').default;
  var leaveModule = require('react-hot-loader').leaveModule;
  if (!reactHotLoader) {
    return;
  }
${t.map(({variableName:e,uniqueLocalName:t})=>`  reactHotLoader.register(${e}, "${t}", ${JSON.stringify(this.filePath||``)});`).join(`
`)}
  leaveModule(module);
})();`}process(){return!1}},EE=new Set(`break.case.catch.class.const.continue.debugger.default.delete.do.else.export.extends.finally.for.function.if.import.in.instanceof.new.return.super.switch.this.throw.try.typeof.var.void.while.with.yield.enum.implements.interface.let.package.private.protected.public.static.await.false.null.true`.split(`.`));function eD(e){if(e.length===0||!t4[e.charCodeAt(0)])return!1;for(let t=1;t<e.length;t++)if(!e4[e.charCodeAt(t)])return!1;return!EE.has(e)}var tD=class extends S3{constructor(e,t,n){super(),this.rootTransformer=e,this.tokens=t,this.isImportsTransformEnabled=n}process(){return this.rootTransformer.processPossibleArrowParamEnd()||this.rootTransformer.processPossibleAsyncArrowWithTypeParams()||this.rootTransformer.processPossibleTypeRange()?!0:this.tokens.matches1(I._public)||this.tokens.matches1(I._protected)||this.tokens.matches1(I._private)||this.tokens.matches1(I._abstract)||this.tokens.matches1(I._readonly)||this.tokens.matches1(I._override)||this.tokens.matches1(I.nonNullAssertion)?(this.tokens.removeInitialToken(),!0):this.tokens.matches1(I._enum)||this.tokens.matches2(I._const,I._enum)?(this.processEnum(),!0):this.tokens.matches2(I._export,I._enum)||this.tokens.matches3(I._export,I._const,I._enum)?(this.processEnum(!0),!0):!1}processEnum(e=!1){for(this.tokens.removeInitialToken();this.tokens.matches1(I._const)||this.tokens.matches1(I._enum);)this.tokens.removeToken();let t=this.tokens.identifierName();this.tokens.removeToken(),e&&!this.isImportsTransformEnabled&&this.tokens.appendCode(`export `),this.tokens.appendCode(`var ${t}; (function (${t})`),this.tokens.copyExpectedToken(I.braceL),this.processEnumBody(t),this.tokens.copyExpectedToken(I.braceR),e&&this.isImportsTransformEnabled?this.tokens.appendCode(`)(${t} || (exports.${t} = ${t} = {}));`):this.tokens.appendCode(`)(${t} || (${t} = {}));`)}processEnumBody(e){let t=null;for(;!this.tokens.matches1(I.braceR);){let{nameStringCode:n,variableName:r}=this.extractEnumKeyInfo(this.tokens.currentToken());this.tokens.removeInitialToken(),this.tokens.matches3(I.eq,I.string,I.comma)||this.tokens.matches3(I.eq,I.string,I.braceR)?this.processStringLiteralEnumMember(e,n,r):this.tokens.matches1(I.eq)?this.processExplicitValueEnumMember(e,n,r):this.processImplicitValueEnumMember(e,n,r,t),this.tokens.matches1(I.comma)&&this.tokens.removeToken(),t=r??`${e}[${n}]`}}extractEnumKeyInfo(e){if(e.type===I.name){let t=this.tokens.identifierNameForToken(e);return{nameStringCode:`"${t}"`,variableName:eD(t)?t:null}}if(e.type===I.string){let t=this.tokens.stringValueForToken(e);return{nameStringCode:this.tokens.code.slice(e.start,e.end),variableName:eD(t)?t:null}}throw Error(`Expected name or string at beginning of enum element.`)}processStringLiteralEnumMember(e,t,n){n==null?(this.tokens.appendCode(`${e}[${t}]`),this.tokens.copyToken(),this.tokens.copyToken(),this.tokens.appendCode(`;`)):(this.tokens.appendCode(`const ${n}`),this.tokens.copyToken(),this.tokens.copyToken(),this.tokens.appendCode(`; ${e}[${t}] = ${n};`))}processExplicitValueEnumMember(e,t,n){let r=this.tokens.currentToken().rhsEndIndex;if(r==null)throw Error(`Expected rhsEndIndex on enum assign.`);if(n!=null){for(this.tokens.appendCode(`const ${n}`),this.tokens.copyToken();this.tokens.currentIndex()<r;)this.rootTransformer.processToken();this.tokens.appendCode(`; ${e}[${e}[${t}] = ${n}] = ${t};`)}else{for(this.tokens.appendCode(`${e}[${e}[${t}]`),this.tokens.copyToken();this.tokens.currentIndex()<r;)this.rootTransformer.processToken();this.tokens.appendCode(`] = ${t};`)}}processImplicitValueEnumMember(e,t,n,r){let i=r==null?`0`:`${r} + 1`;n!=null&&(this.tokens.appendCode(`const ${n} = ${i}; `),i=n),this.tokens.appendCode(`${e}[${e}[${t}] = ${i}] = ${t};`)}},nD=class e{__init(){this.transformers=[]}__init2(){this.generatedVariables=[]}constructor(t,n,r,i){e.prototype.__init.call(this),e.prototype.__init2.call(this),this.nameManager=t.nameManager,this.helperManager=t.helperManager;let{tokenProcessor:a,importProcessor:o}=t;this.tokens=a,this.isImportsTransformEnabled=n.includes(`imports`),this.isReactHotLoaderTransformEnabled=n.includes(`react-hot-loader`),this.disableESTransforms=!!i.disableESTransforms,i.disableESTransforms||(this.transformers.push(new CE(a,this.nameManager)),this.transformers.push(new xE(a)),this.transformers.push(new SE(a,this.nameManager))),n.includes(`jsx`)&&(i.jsxRuntime!==`preserve`&&this.transformers.push(new C3(this,a,o,this.nameManager,i)),this.transformers.push(new wE(this,a,o,i)));let s=null;if(n.includes(`react-hot-loader`)){if(!i.filePath)throw Error(`filePath is required when using the react-hot-loader transform.`);s=new TE(a,i.filePath),this.transformers.push(s)}if(n.includes(`imports`)){if(o===null)throw Error(`Expected non-null importProcessor with imports transform enabled.`);this.transformers.push(new mE(this,a,o,this.nameManager,this.helperManager,s,r,!!i.enableLegacyTypeScriptModuleInterop,n.includes(`typescript`),n.includes(`flow`),!!i.preserveDynamicImport,!!i.keepUnusedImports))}else this.transformers.push(new hE(a,this.nameManager,this.helperManager,s,n.includes(`typescript`),n.includes(`flow`),!!i.keepUnusedImports,i));n.includes(`flow`)&&this.transformers.push(new gE(this,a,n.includes(`imports`))),n.includes(`typescript`)&&this.transformers.push(new tD(this,a,n.includes(`imports`))),n.includes(`jest`)&&this.transformers.push(new bE(this,a,this.nameManager,o))}transform(){this.tokens.reset(),this.processBalancedCode();let e=this.isImportsTransformEnabled?`"use strict";`:``;for(let t of this.transformers)e+=t.getPrefixCode();e+=this.helperManager.emitHelpers(),e+=this.generatedVariables.map(e=>` var ${e};`).join(``);for(let t of this.transformers)e+=t.getHoistedCode();let t=``;for(let e of this.transformers)t+=e.getSuffixCode();let n=this.tokens.finish(),{code:r}=n;if(r.startsWith(`#!`)){let i=r.indexOf(`
`);return i===-1&&(i=r.length,r+=`
`),{code:r.slice(0,i+1)+e+r.slice(i+1)+t,mappings:this.shiftMappings(n.mappings,e.length)}}return{code:e+r+t,mappings:this.shiftMappings(n.mappings,e.length)}}processBalancedCode(){let e=0,t=0;for(;!this.tokens.isAtEnd();){if(this.tokens.matches1(I.braceL)||this.tokens.matches1(I.dollarBraceL))e++;else if(this.tokens.matches1(I.braceR)){if(e===0)return;e--}if(this.tokens.matches1(I.parenL))t++;else if(this.tokens.matches1(I.parenR)){if(t===0)return;t--}this.processToken()}}processToken(){if(this.tokens.matches1(I._class))this.processClass();else{for(let e of this.transformers)if(e.process())return;this.tokens.copyToken()}}processNamedClass(){if(!this.tokens.matches2(I._class,I.name))throw Error(`Expected identifier for exported class name.`);let e=this.tokens.identifierNameAtIndex(this.tokens.currentIndex()+1);return this.processClass(),e}processClass(){let e=nE(this,this.tokens,this.nameManager,this.disableESTransforms),t=(e.headerInfo.isExpression||!e.headerInfo.className)&&e.staticInitializerNames.length+e.instanceInitializerNames.length>0,n=e.headerInfo.className;t&&(n=this.nameManager.claimFreeName(`_class`),this.generatedVariables.push(n),this.tokens.appendCode(` (${n} =`));let r=this.tokens.currentToken().contextId;if(r==null)throw Error(`Expected class to have a context ID.`);for(this.tokens.copyExpectedToken(I._class);!this.tokens.matchesContextIdAndLabel(I.braceL,r);)this.processToken();this.processClassBody(e,n);let i=e.staticInitializerNames.map(e=>`${n}.${e}()`);t?this.tokens.appendCode(`, ${i.map(e=>`${e}, `).join(``)}${n})`):e.staticInitializerNames.length>0&&this.tokens.appendCode(` ${i.map(e=>`${e};`).join(` `)}`)}processClassBody(e,t){let{headerInfo:n,constructorInsertPos:r,constructorInitializerStatements:i,fields:a,instanceInitializerNames:o,rangesToRemove:s}=e,c=0,l=0,u=this.tokens.currentToken().contextId;if(u==null)throw Error(`Expected non-null context ID on class.`);this.tokens.copyExpectedToken(I.braceL),this.isReactHotLoaderTransformEnabled&&this.tokens.appendCode(`__reactstandin__regenerateByEval(key, code) {this[key] = eval(code);}`);let d=i.length+o.length>0;if(r===null&&d){let e=this.makeConstructorInitCode(i,o,t);if(n.hasSuperclass){let t=this.nameManager.claimFreeName(`args`);this.tokens.appendCode(`constructor(...${t}) { super(...${t}); ${e}; }`)}else this.tokens.appendCode(`constructor() { ${e}; }`)}for(;!this.tokens.matchesContextIdAndLabel(I.braceR,u);)if(c<a.length&&this.tokens.currentIndex()===a[c].start){let e=!1;for(this.tokens.matches1(I.bracketL)?this.tokens.copyTokenWithPrefix(`${a[c].initializerName}() {this`):this.tokens.matches1(I.string)||this.tokens.matches1(I.num)?(this.tokens.copyTokenWithPrefix(`${a[c].initializerName}() {this[`),e=!0):this.tokens.copyTokenWithPrefix(`${a[c].initializerName}() {this.`);this.tokens.currentIndex()<a[c].end;)e&&this.tokens.currentIndex()===a[c].equalsIndex&&this.tokens.appendCode(`]`),this.processToken();this.tokens.appendCode(`}`),c++}else if(l<s.length&&this.tokens.currentIndex()>=s[l].start){for(this.tokens.currentIndex()<s[l].end&&this.tokens.removeInitialToken();this.tokens.currentIndex()<s[l].end;)this.tokens.removeToken();l++}else this.tokens.currentIndex()===r&&(this.tokens.copyToken(),d&&this.tokens.appendCode(`;${this.makeConstructorInitCode(i,o,t)};`)),this.processToken();this.tokens.copyExpectedToken(I.braceR)}makeConstructorInitCode(e,t,n){return[...e,...t.map(e=>`${n}.prototype.${e}.call(this)`)].join(`;`)}processPossibleArrowParamEnd(){if(this.tokens.matches2(I.parenR,I.colon)&&this.tokens.tokenAtRelativeIndex(1).isType){let e=this.tokens.currentIndex()+1;for(;this.tokens.tokens[e].isType;)e++;if(this.tokens.matches1AtIndex(e,I.arrow)){for(this.tokens.removeInitialToken();this.tokens.currentIndex()<e;)this.tokens.removeToken();return this.tokens.replaceTokenTrimmingLeftWhitespace(`) =>`),!0}}return!1}processPossibleAsyncArrowWithTypeParams(){if(!this.tokens.matchesContextual(F._async)&&!this.tokens.matches1(I._async))return!1;let e=this.tokens.tokenAtRelativeIndex(1);if(e.type!==I.lessThan||!e.isType)return!1;let t=this.tokens.currentIndex()+1;for(;this.tokens.tokens[t].isType;)t++;if(this.tokens.matches1AtIndex(t,I.parenL)){for(this.tokens.replaceToken(`async (`),this.tokens.removeInitialToken();this.tokens.currentIndex()<t;)this.tokens.removeToken();return this.tokens.removeToken(),this.processBalancedCode(),this.processToken(),!0}return!1}processPossibleTypeRange(){if(this.tokens.currentToken().isType){for(this.tokens.removeInitialToken();this.tokens.currentToken().isType;)this.tokens.removeToken();return!0}return!1}shiftMappings(e,t){for(let n=0;n<e.length;n++){let r=e[n];r!==void 0&&(e[n]=r+t)}return e}};t((e=>{e.__esModule=!0,e.LinesAndColumns=void 0;var t=`
`,n=`\r`;e.LinesAndColumns=function(){function e(e){this.string=e;for(var r=[0],i=0;i<e.length;)switch(e[i]){case t:i+=t.length,r.push(i);break;case n:i+=n.length,e[i]===t&&(i+=t.length),r.push(i);break;default:i++}this.offsets=r}return e.prototype.locationForIndex=function(e){if(e<0||e>this.string.length)return null;for(var t=0,n=this.offsets;n[t+1]<=e;)t++;var r=e-n[t];return{line:t,column:r}},e.prototype.indexForLocation=function(e){var t=e.line,n=e.column;return t<0||t>=this.offsets.length||n<0||n>this.lengthOfLine(t)?null:this.offsets[t]+n},e.prototype.lengthOfLine=function(e){var t=this.offsets[e];return(e===this.offsets.length-1?this.string.length:this.offsets[e+1])-t},e}()}))();function rD(e){let t=new Set;for(let n=0;n<e.tokens.length;n++)e.matches1AtIndex(n,I._import)&&!e.matches3AtIndex(n,I._import,I.name,I.eq)&&iD(e,n,t);return t}function iD(e,t,n){t++,e.matches1AtIndex(t,I.parenL)||(e.matches1AtIndex(t,I.name)&&(n.add(e.identifierNameAtIndex(t)),t++,e.matches1AtIndex(t,I.comma)&&t++),e.matches1AtIndex(t,I.star)&&(t+=2,n.add(e.identifierNameAtIndex(t)),t++),e.matches1AtIndex(t,I.braceL)&&(t++,aD(e,t,n)))}function aD(e,t,n){for(;;){if(e.matches1AtIndex(t,I.braceR))return;let r=_3(e,t);if(t=r.endIndex,r.isType||n.add(r.rightName),e.matches2AtIndex(t,I.comma,I.braceR)||e.matches1AtIndex(t,I.braceR))return;if(e.matches1AtIndex(t,I.comma))t++;else throw Error(`Unexpected token: ${JSON.stringify(e.tokens[t])}`)}}function oD(e,t){{let e=t;wb.strictCheck(e)}try{let n=sD(e,t),r=new nD(n,t.transforms,!!t.enableLegacyBabel5ModuleInterop,t).transform(),i={code:r.code};if(t.sourceMapOptions){if(!t.filePath)throw Error(`filePath must be specified when generating a source map.`);i={...i,sourceMap:ub(r,t.filePath,t.sourceMapOptions,e,n.tokenProcessor.tokens)}}return i}catch(e){throw t.filePath&&(e.message=`Error transforming ${t.filePath}: ${e.message}`),e}}function sD(e,t){let n=t.transforms.includes(`jsx`),r=t.transforms.includes(`typescript`),i=t.transforms.includes(`flow`),a=t.disableESTransforms===!0,o=ET(e,n,r,i),s=o.tokens,c=o.scopes,l=new yb(e,s),u=new pb(l),d=new tE(e,s,i,a,u),f=!!t.enableLegacyTypeScriptModuleInterop,p=null;return t.transforms.includes(`imports`)?((p=new a6(l,d,f,t,t.transforms.includes(`typescript`),!!t.keepUnusedImports,u)).preprocessTokens(),mb(d,c,p.getGlobalNames()),t.transforms.includes(`typescript`)&&!t.keepUnusedImports&&p.pruneTypeOnlyImports()):t.transforms.includes(`typescript`)&&!t.keepUnusedImports&&mb(d,c,rD(d)),{tokenProcessor:d,scopes:c,nameManager:l,importProcessor:p,helperManager:u}}function cD(e,t,n){let r=n?.outputFiles?.find(e=>e.name.endsWith(`.js`))?.text;if(!r)try{r=oD(e,{transforms:[`typescript`],filePath:t}).code}catch(e){throw Error(`Failed to transpile ${t} as TypeScript: ${e.message??String(e)}`)}return r.replace(/^(?:import|export)\s+.*(?:from\s+)?["'][^"']*["'];?\s*$/gm,``).replace(/^\s*export\s*\{[^}]*\};?\s*$/gm,``).replace(/^(?:const|let|var)\s+\{[^}]*\}\s*=\s*require\s*\([^)]*\);?\s*$/gm,``).replace(/^\s+/,``)}function lD(e){return e===`logic`||e===`clock`||e===`reset`}function uD(e){return e.kind===`string`?`string`:e.is4state?`FourStateSignalValue`:`bigint`}function dD(e,t){return`${function(e){return Object.values(e).some(e=>e.kind!==`clock`&&e.direction!==`output`&&e.is4state)}(t)?`import type { FourStateSignalValue, ModuleDefinition } from "@celox-sim/celox";`:`import type { ModuleDefinition } from "@celox-sim/celox";`}

export interface ${e}Ports {
${Object.entries(t).filter(([,e])=>e.kind!==`clock`).map(([e,t])=>{let n=t.kind===`string`?`string`:`bigint`;return t.isArray?`  readonly ${e}: { at(i: number): ${n};${t.direction===`output`?``:` set(i: number, value: ${uD(t)}): void;`} readonly length: number };`:t.direction===`output`?`  readonly ${e}: ${n};`:[`  get ${e}(): ${n};`,`  set ${e}(value: ${uD(t)});`].join(`
`)}).join(`
`)}
}

export declare const ${e}: ModuleDefinition<${e}Ports>;
`}function fD(e){let t={};for(let[n,r]of Object.entries(e)){let e=r.kind??r.type??`logic`,i=e===`clock`||e===`reset`||e===`bit`||e===`string`?e:`logic`;t[n]={direction:r.direction===`output`||r.direction===`inout`?r.direction:`input`,kind:i,width:r.width||1,is4state:r.is4state??r.is_4state??lD(i),...r.arrayDims?.length?{isArray:!0}:{}}}return t}function pD(e){let t={},n=/(\w+)\s*:\s*(input|output|inout)\s+(?:'[_a-zA-Z]*\s+)?(logic|bit|clock|reset)(?:<(\d+)>)?/g,r;for(;(r=n.exec(e))!==null;){let e=r[3];t[r[1]]={direction:r[2],kind:e,width:r[4]?parseInt(r[4],10):1,is4state:lD(e)}}return t}function mD(e){let t=``,n=e;do t=String.fromCharCode(n%94+33)+t,n=Math.floor(n/94)-1;while(n>=0);return t}function hD(e,t,n){return e===1?`${t}${n}`:`b${t.toString(2)} ${n}`}function gD(e){let t=[];t.push(`$date`,`  ${new Date().toISOString()}`,`$end`),t.push(`$version celox-playground $end`),t.push(`$timescale 1ps $end`),t.push(`$scope module top $end`);let n=e.signals.map((e,t)=>mD(t));for(let r=0;r<e.signals.length;r++)t.push(`$var wire ${e.signals[r].width} ${n[r]} ${e.signals[r].name} $end`);if(t.push(`$upscope $end`),t.push(`$enddefinitions $end`),t.push(`$dumpvars`),e.snapshots.length>0)for(let r=0;r<e.signals.length;r++)t.push(hD(e.signals[r].width,e.snapshots[0].values[r],n[r]));t.push(`$end`);let r=null;for(let i of e.snapshots){t.push(`#${i.timestamp}`);for(let a=0;a<e.signals.length;a++)r&&r[a]===i.values[a]||t.push(hD(e.signals[a].width,i.values[a],n[a]));r=[...i.values]}return`${t.join(`
`)}
`}var _D=[{value:`hex`,label:`Hex`},{value:`dec`,label:`Dec`},{value:`oct`,label:`Oct`},{value:`bin`,label:`Bin`}];function vD(e,t,n){switch(n){case`hex`:return`0x${e.toString(16).toUpperCase()}`;case`dec`:return e.toString(10);case`oct`:return`0o${e.toString(8)}`;case`bin`:return`0b${e.toString(2).padStart(t,`0`)}`}}function yD(e){return e<=8?`dec`:`hex`}var bD=`#0d1117`,xD=`#161b22`,SD=`#3fb950`,CD=`#58a6ff`,wD=`#0d2847`,TD=`#8b949e`,ED=`#21262d`,eO=`#c9d1d9`,tO=`#8b949e`,nO=`#e94560`,rO=`#0f1419`,iO=30,aO=150,oO=26,sO=5,cO=3,lO=class{canvas;ctx;trace=null;scrollX=0;scrollY=0;pxPerUnit=4;cursorTime=null;container;resizeObs;radixMap=new Map;ctxMenu=null;constructor(e){this.container=e,this.canvas=document.createElement(`canvas`),this.canvas.style.cssText=`display:block;width:100%;height:100%;`,e.appendChild(this.canvas),this.ctx=this.canvas.getContext(`2d`),this.canvas.addEventListener(`wheel`,this.onWheel.bind(this),{passive:!1}),this.canvas.addEventListener(`click`,this.onClick.bind(this)),this.canvas.addEventListener(`contextmenu`,this.onContextMenu.bind(this)),this.resizeObs=new ResizeObserver(()=>this.render()),this.resizeObs.observe(e)}setTrace(e){if(this.trace=e,e.snapshots.length>1){let t=e.snapshots[e.snapshots.length-1].timestamp,n=this.container.clientWidth-aO-60;t>0&&n>0&&(this.pxPerUnit=Math.max(.5,Math.min(40,n/t)))}this.scrollX=0,this.scrollY=0,this.cursorTime=null,this.render()}hasTrace(){return this.trace!==null&&this.trace.snapshots.length>0}fit(){if(!this.trace||this.trace.snapshots.length<2)return;let e=this.trace.snapshots[this.trace.snapshots.length-1].timestamp,t=this.container.clientWidth-aO-60;e>0&&t>0&&(this.pxPerUnit=Math.max(.5,Math.min(40,t/e))),this.scrollX=0,this.render()}zoomIn(){this.pxPerUnit=Math.min(100,this.pxPerUnit*1.4),this.render()}zoomOut(){this.pxPerUnit=Math.max(.1,this.pxPerUnit/1.4),this.render()}render(){let e=window.devicePixelRatio||1,t=this.container.clientWidth,n=this.container.clientHeight;if(t===0||n===0)return;this.canvas.width=t*e,this.canvas.height=n*e,this.canvas.style.width=`${t}px`,this.canvas.style.height=`${n}px`;let r=this.ctx;if(r.setTransform(e,0,0,e,0,0),!this.trace||this.trace.snapshots.length===0){r.fillStyle=bD,r.fillRect(0,0,t,n),r.fillStyle=tO,r.font=`13px system-ui, sans-serif`,r.textAlign=`center`,r.fillText(`No waveform data. Use sim.dump(timestamp) in your test.`,t/2,n/2);return}let{signals:i,snapshots:a}=this.trace,o=a[a.length-1].timestamp,s=e=>aO+e*this.pxPerUnit-this.scrollX;r.fillStyle=bD,r.fillRect(0,0,t,n);for(let e=0;e<i.length;e++){let i=oO+e*iO-this.scrollY;i+iO<oO||i>n||e%2==1&&(r.fillStyle=rO,r.fillRect(aO,Math.max(oO,i),t-aO,iO))}let c=this.tickInterval(),l=Math.floor(this.scrollX/this.pxPerUnit/c)*c;r.strokeStyle=ED,r.lineWidth=1;for(let e=l;e<=o+c;e+=c){let i=s(e);i<aO||i>t||(r.beginPath(),r.moveTo(i,oO),r.lineTo(i,n),r.stroke())}r.save(),r.beginPath(),r.rect(aO,oO,t-aO,n-oO),r.clip();for(let e=0;e<i.length;e++){let i=oO+e*iO-this.scrollY;i+iO<oO||i>n||this.drawTrace(r,e,i,t,s)}if(r.restore(),this.cursorTime!==null){let e=s(this.cursorTime);e>=aO&&e<=t&&(r.strokeStyle=nO,r.lineWidth=1,r.setLineDash([4,3]),r.beginPath(),r.moveTo(e,oO),r.lineTo(e,n),r.stroke(),r.setLineDash([]))}r.strokeStyle=ED,r.lineWidth=1;for(let e=0;e<=i.length;e++){let i=oO+e*iO-this.scrollY;i<oO||i>n||(r.beginPath(),r.moveTo(0,i),r.lineTo(t,i),r.stroke())}r.fillStyle=xD,r.fillRect(0,oO,aO,n-oO),r.strokeStyle=ED,r.lineWidth=1,r.beginPath(),r.moveTo(aO,0),r.lineTo(aO,n),r.stroke();for(let e=0;e<i.length;e++){let t=oO+e*iO-this.scrollY;if(t+iO<oO||t>n)continue;r.strokeStyle=ED,r.beginPath(),r.moveTo(0,t+iO),r.lineTo(aO,t+iO),r.stroke(),r.fillStyle=eO,r.font=`11px "Fira Code", monospace`,r.textAlign=`right`;let a=i[e].name,o=t+iO/2+4;if(r.fillText(a,140,o),i[e].width>1){let t=this.getRadix(i[e].name,i[e].width);r.fillStyle=tO,r.font=`9px system-ui, sans-serif`,r.textAlign=`right`,r.fillText(`[${i[e].width-1}:0] ${t}`,140,o+11)}}if(this.cursorTime!==null){let e=this.findSnapshotAt(this.cursorTime);if(e>=0)for(let t=0;t<i.length;t++){let o=oO+t*iO-this.scrollY;if(o+iO<oO||o>n)continue;let s=a[e].values[t],c=i[t],l=this.getRadix(c.name,c.width),u=c.width===1?`${s}`:vD(s,c.width,l);r.fillStyle=nO,r.font=`9px monospace`,r.textAlign=`left`,r.fillText(u,6,o+iO/2+4)}}r.fillStyle=xD,r.fillRect(0,0,t,oO),r.strokeStyle=ED,r.lineWidth=1,r.beginPath(),r.moveTo(0,oO),r.lineTo(t,oO),r.stroke(),r.fillStyle=TD,r.font=`10px system-ui, sans-serif`,r.textAlign=`center`;for(let e=l;e<=o+c;e+=c){let n=s(e);n<130||n>t+20||(r.strokeStyle=TD,r.beginPath(),r.moveTo(n,21),r.lineTo(n,oO),r.stroke(),r.fillText(`${e}`,n,18))}if(this.cursorTime!==null){let e=s(this.cursorTime);e>=aO&&e<=t&&(r.fillStyle=nO,r.font=`bold 10px system-ui, sans-serif`,r.textAlign=`center`,r.fillText(`t=${this.cursorTime}`,e,12))}r.fillStyle=tO,r.font=`10px system-ui, sans-serif`,r.textAlign=`center`,r.fillText(`ns`,aO/2,18)}clear(){this.trace=null,this.render()}destroy(){this.resizeObs.disconnect(),this.canvas.remove()}drawTrace(e,t,n,r,i){let{signals:a,snapshots:o}=this.trace,s=a[t],c=n+sO,l=n+iO-sO,u=(c+l)/2;o.length!==0&&(s.width===1?this.draw1bit(e,t,c,l,r,i):this.drawBus(e,t,c,l,u,r,i))}draw1bit(e,t,n,r,i,a){let{snapshots:o}=this.trace;e.strokeStyle=SD,e.lineWidth=1.5,e.beginPath();let s=!1;for(let c=0;c<o.length;c++){let l=o[c].values[t],u=a(o[c].timestamp),d=l?n:r,f=c<o.length-1?a(o[c+1].timestamp):Math.max(u+30,i);if(!(f<aO&&c<o.length-1)){if(!s)e.moveTo(Math.max(aO,u),d),s=!0;else{let i=o[c-1].values[t],a=i?n:r;e.lineTo(u,a),i!==l&&e.lineTo(u,d)}e.lineTo(Math.min(f,i+10),d)}}e.stroke()}drawBus(e,t,n,r,i,a,o){let{signals:s,snapshots:c}=this.trace,l=s[t];for(let s=0;s<c.length;s++){let u=c[s].values[t],d=o(c[s].timestamp),f=s<c.length-1?o(c[s+1].timestamp):Math.max(d+50,a);if(f<aO||d>a)continue;let p=Math.max(aO,d),m=Math.min(a+10,f),h=p+(d>=aO?cO:0);e.fillStyle=wD,e.beginPath(),e.moveTo(h,n),e.lineTo(m,n),e.lineTo(m,r),e.lineTo(h,r),e.closePath(),e.fill(),e.strokeStyle=CD,e.lineWidth=1,e.beginPath(),e.moveTo(h,n),e.lineTo(m,n),e.stroke(),e.beginPath(),e.moveTo(h,r),e.lineTo(m,r),e.stroke(),d>=aO&&(e.beginPath(),e.moveTo(d,i),e.lineTo(d+cO,n),e.stroke(),e.beginPath(),e.moveTo(d,i),e.lineTo(d+cO,r),e.stroke());let g=m-h-4;if(g>18){let t=this.getRadix(l.name,l.width),n=vD(u,l.width,t);e.fillStyle=eO,e.font=`10px "Fira Code", monospace`,e.textAlign=`center`,e.fillText(n,(h+m)/2,i+3,g)}}}tickInterval(){let e=60/this.pxPerUnit,t=10**Math.floor(Math.log10(e)),n=e/t;return Math.max(1,(n<=1?1:n<=2?2:n<=5?5:10)*t)}findSnapshotAt(e){let t=this.trace.snapshots;if(t.length===0)return-1;let n=0,r=t.length-1;for(;n<r;){let i=n+r+1>>>1;t[i].timestamp<=e?n=i:r=i-1}return t[n].timestamp<=e?n:-1}onWheel(e){if(e.preventDefault(),e.ctrlKey||e.metaKey){let t=this.canvas.getBoundingClientRect(),n=e.clientX-t.left,r=(n-aO+this.scrollX)/this.pxPerUnit,i=e.deltaY>0?.8:1.25;this.pxPerUnit=Math.max(.1,Math.min(100,this.pxPerUnit*i)),this.scrollX=r*this.pxPerUnit-(n-aO),this.scrollX=Math.max(0,this.scrollX)}else if(e.shiftKey)this.scrollX=Math.max(0,this.scrollX+e.deltaY);else if(this.trace){let t=Math.max(0,this.trace.signals.length*iO-(this.container.clientHeight-oO));this.scrollY=Math.max(0,Math.min(t,this.scrollY+e.deltaY))}this.render()}onClick(e){this.dismissCtxMenu();let t=this.canvas.getBoundingClientRect(),n=e.clientX-t.left;n>aO&&(this.cursorTime=Math.max(0,Math.round((n-aO+this.scrollX)/this.pxPerUnit)),this.render())}getRadix(e,t){return this.radixMap.get(e)??yD(t)}signalAtY(e){let t=e-this.canvas.getBoundingClientRect().top,n=Math.floor((t-oO+this.scrollY)/iO);return!this.trace||n<0||n>=this.trace.signals.length?-1:n}onContextMenu(e){let t=this.canvas.getBoundingClientRect();if(e.clientX-t.left>aO)return;let n=this.signalAtY(e.clientY);if(n<0||!this.trace)return;let r=this.trace.signals[n];if(r.width<=1)return;e.preventDefault(),this.dismissCtxMenu();let i=document.createElement(`div`);i.style.cssText=`
			position: fixed; left: ${e.clientX}px; top: ${e.clientY}px;
			background: #1c2333; border: 1px solid #0f3460; border-radius: 4px;
			padding: 4px 0; z-index: 9999; font-size: 12px; font-family: system-ui, sans-serif;
			box-shadow: 0 4px 12px rgba(0,0,0,0.5); min-width: 100px;
		`;let a=this.getRadix(r.name,r.width);for(let e of _D){let t=document.createElement(`div`);t.textContent=e.label,t.style.cssText=`
				padding: 4px 16px; cursor: pointer; color: ${e.value===a?`#e94560`:`#c9d1d9`};
				font-weight: ${e.value===a?`600`:`400`};
			`,t.addEventListener(`mouseenter`,()=>{t.style.background=`#0f3460`}),t.addEventListener(`mouseleave`,()=>{t.style.background=`transparent`}),t.addEventListener(`click`,()=>{this.radixMap.set(r.name,e.value),this.dismissCtxMenu(),this.render()}),i.appendChild(t)}document.body.appendChild(i),this.ctxMenu=i;let o=()=>{this.dismissCtxMenu(),document.removeEventListener(`click`,o)};setTimeout(()=>document.addEventListener(`click`,o),0)}dismissCtxMenu(){this.ctxMenu&&=(this.ctxMenu.remove(),null)}},uO=`[project]
name    = "playground"
version = "0.1.0"

[build]
clock_type = "posedge"
reset_type = "async_low"
sources    = ["src"]
`,dO=`[simulation]
max_steps = 100
`,fO={adder:{veryl:`module Adder (
    clk: input clock,
    rst: input reset,
    a:   input logic<16>,
    b:   input logic<16>,
    sum: output logic<17>,
) {
    always_comb {
        sum = a + b;
    }
}`,testbench:`import { describe, it, expect } from "vitest";
import { Simulator } from "@celox-sim/celox";
import { Adder } from "../src/Adder.veryl";

describe("Adder", () => {
    it("adds two small numbers", () => {
        const sim = Simulator.create(Adder);
        sim.dut.a = 100n;
        sim.dut.b = 200n;
        expect(sim.dut.sum).toBe(300n);
        sim.dispose();
    });

    it("handles overflow", () => {
        const sim = Simulator.create(Adder);
        sim.dut.a = 0xFFFFn;
        sim.dut.b = 1n;
        expect(sim.dut.sum).toBe(0x10000n);
        sim.dispose();
    });
});
`},counter:{veryl:`module Counter (
    clk: input clock,
    rst: input reset,
    en:  input logic,
    count: output logic<8>,
) {
    var count_r: logic<8>;
    always_ff (clk, rst) {
        if_reset {
            count_r = 0;
        } else if en {
            count_r = count_r + 1;
        }
    }
    always_comb {
        count = count_r;
    }
}`,testbench:`import { describe, it, expect } from "vitest";
import { Simulator } from "@celox-sim/celox";
import { Counter } from "../src/Counter.veryl";

describe("Counter", () => {
    it("resets to zero", () => {
        const sim = Simulator.create(Counter);
        const rst = sim.event("rst");

        // Assert async reset (active-low)
        sim.dut.rst = 0n;
        sim.tick(rst);
        expect(sim.dut.count).toBe(0n);
        sim.dispose();
    });

    it("counts up when enabled", () => {
        const sim = Simulator.create(Counter);
        const rst = sim.event("rst");

        // Assert async reset
        sim.dut.rst = 0n;
        sim.tick(rst);

        // Release reset, enable counting
        sim.dut.rst = 1n;
        sim.dut.en = 1n;
        for (let i = 0; i < 5; i++) sim.tick();

        expect(sim.dut.count).toBe(5n);
        sim.dispose();
    });
});
`},counter_sim:{veryl:`module Counter (
    clk: input clock,
    rst: input reset,
    en:  input logic,
    count: output logic<8>,
) {
    var count_r: logic<8>;
    always_ff (clk, rst) {
        if_reset {
            count_r = 0;
        } else if en {
            count_r = count_r + 1;
        }
    }
    always_comb {
        count = count_r;
    }
}`,testbench:`import { describe, it, expect } from "vitest";
import { Simulation } from "@celox-sim/celox";
import { Counter } from "../src/Counter.veryl";

describe("Counter (Simulation)", () => {
    it("resets and counts with time-based simulation", () => {
        const sim = Simulation.create(Counter);
        sim.addClock("clk", { period: 10 });

        // Assert and release async reset automatically
        sim.reset("rst");

        // Enable counting
        sim.dut.en = 1n;

        // Wait for 5 rising clock edges
        sim.waitForCycles("clk", 5);
        expect(sim.dut.count).toBe(5n);

        // Run for 30 more time units (3 more cycles)
        const t = sim.time();
        sim.runUntil(t + 30);
        expect(sim.dut.count).toBe(8n);

        sim.dispose();
    });

    it("stays at zero when disabled", () => {
        const sim = Simulation.create(Counter);
        sim.addClock("clk", { period: 10 });
        sim.reset("rst");

        sim.dut.en = 0n;
        sim.waitForCycles("clk", 5);
        expect(sim.dut.count).toBe(0n);

        sim.dispose();
    });
});
`},counter_vcd:{veryl:`module Counter (
    clk: input clock,
    rst: input reset,
    en:  input logic,
    count: output logic<8>,
) {
    var count_r: logic<8>;
    always_ff (clk, rst) {
        if_reset {
            count_r = 0;
        } else if en {
            count_r = count_r + 1;
        }
    }
    always_comb {
        count = count_r;
    }
}`,testbench:`import { describe, it, expect } from "vitest";
import { Simulation } from "@celox-sim/celox";
import { Counter } from "../src/Counter.veryl";

describe("Counter (Waveform)", () => {
    it("counts up with enable", () => {
        const sim = Simulation.create(Counter);
        sim.addClock("clk", { period: 10 });

        sim.dump(sim.time());
        sim.reset("rst");
        sim.dump(sim.time());

        sim.dut.en = 1n;
        sim.dump(sim.time());

        for (let i = 0; i < 100; i++) {
            const t = sim.step();
            if (t === null) break;
            sim.dump(t);
        }

        expect(sim.dut.count).toBeGreaterThan(0n);
        sim.dispose();
    });

    it("stays zero with enable off", () => {
        const sim = Simulation.create(Counter);
        sim.addClock("clk", { period: 10 });

        sim.dump(sim.time());
        sim.reset("rst");
        sim.dump(sim.time());

        sim.dut.en = 0n;
        sim.dump(sim.time());

        for (let i = 0; i < 60; i++) {
            const t = sim.step();
            if (t === null) break;
            sim.dump(t);
        }

        expect(sim.dut.count).toBe(0n);
        sim.dispose();
    });
});
`},four_state:{veryl:`module FourStateDemo (
    a: input logic<8>,
    b: input logic<8>,
    array_input: input logic<1> [8],
    snapshot: output logic<8>,
    array_snapshot: output logic<8>,
) {
    assign snapshot = a;

    for i in 0..8 :g {
        assign array_snapshot[i] = array_input[i];
    }
}`,testbench:`import { describe, it, expect } from "vitest";
import { FourState, Simulation, Simulator, X } from "@celox-sim/celox";
import { FourStateDemo } from "../src/FourStateDemo.veryl";

describe("FourStateDemo", () => {
    it("keeps the default simulator in two-state mode", () => {
        const sim = Simulator.create(FourStateDemo);

        expect(sim.fourState("a").mask).toBe(0n);

        sim.dispose();
    });

    it("starts unassigned simulator signals as X", () => {
        const sim = Simulator.create(FourStateDemo, { fourState: true });

        expect(sim.fourState("a").mask).toBe(0xffn);

        sim.dispose();
    });

    it("starts unassigned simulation signals as X", () => {
        const sim = Simulation.create(FourStateDemo, { fourState: true });

        expect(sim.fourState("a").mask).toBe(0xffn);

        sim.dispose();
    });

    it("starts every unpacked array element as X", () => {
        const sim = Simulator.create(FourStateDemo, { fourState: true });

        expect(sim.fourState("array_snapshot").mask).toBe(0xffn);

        sim.dispose();
    });

    it("writes and reads all-X", () => {
        const sim = Simulator.create(FourStateDemo, { fourState: true });

        sim.dut.a = X;

        const a = sim.fourState("a");
        expect(a.value).toBe(0xffn);
        expect(a.mask).toBe(0xffn);

        sim.dispose();
    });

    it("round-trips partial X and clears mask on defined write", () => {
        const sim = Simulator.create(FourStateDemo, { fourState: true });

        sim.dut.b = FourState(0x05, 0xf0);

        const partial = sim.fourState("b");
        expect(partial.value).toBe(0x05n);
        expect(partial.mask).toBe(0xf0n);

        sim.dut.b = 0x33n;

        const defined = sim.fourState("b");
        expect(defined.value).toBe(0x33n);
        expect(defined.mask).toBe(0n);

        sim.dispose();
    });
});
`}};o.register({id:`toml`}),o.setMonarchTokensProvider(`toml`,{tokenizer:{root:[[/\[[^\]]*\]/,`keyword`],[/#.*$/,`comment`],[/[a-zA-Z_][\w-]*(?=\s*=)/,`variable`],[/"[^"]*"/,`string`],[/'[^']*'/,`string`],[/\b(?:true|false)\b/,`keyword`],[/\d[\d._]*/,`number`],[/=/,`operator`]]}}),o.register({id:`veryl`}),o.setMonarchTokensProvider(`veryl`,{keywords:`module.interface.package.function.import.export.input.output.inout.ref.modport.logic.bit.clock.reset.var.let.const.param.localparam.type.assign.always_ff.always_comb.initial.final.if.else.if_reset.for.in.case.switch.default.return.break.pub.proto.embed.include.alias.bind.inst.enum.struct.union.unsafe.step.posedge.negedge.as.repeat.inside`.split(`.`),typeKeywords:[`u8`,`u16`,`u32`,`u64`,`i8`,`i16`,`i32`,`i64`,`bool`],operators:[`=`,`==`,`!=`,`<`,`>`,`<=`,`>=`,`+`,`-`,`*`,`/`,`%`,`&`,`|`,`^`,`~`,`<<`,`>>`,`>>>`,`&&`,`||`,`!`],symbols:/[=><!~?:&|+\-*/^%]+/,tokenizer:{root:[[/[a-zA-Z_]\w*/,{cases:{"@keywords":`keyword`,"@typeKeywords":`type`,"@default":`identifier`}}],[/'[a-zA-Z_]\w*/,`annotation`],[/[{}()[\]]/,`@brackets`],[/@symbols/,{cases:{"@operators":`operator`,"@default":``}}],[/\d[\d_]*/,`number`],[/"([^"\\]|\\.)*$/,`string.invalid`],[/"/,{token:`string.quote`,bracket:`@open`,next:`@string`}],[/\/\/.*$/,`comment`],[/\/\*/,`comment`,`@comment`]],string:[[/[^\\"]+/,`string`],[/"/,{token:`string.quote`,bracket:`@close`,next:`@pop`}]],comment:[[/[^/*]+/,`comment`],[/\*\//,`comment`,`@pop`],[/[/*]/,`comment`]]}}),o.register({id:`systemverilog`}),o.setMonarchTokensProvider(`systemverilog`,{keywords:`module.endmodule.macromodule.interface.endinterface.package.endpackage.program.endprogram.function.endfunction.task.endtask.import.export.input.output.inout.ref.logic.reg.bit.wire.tri.var.genvar.parameter.localparam.typedef.enum.struct.union.packed.signed.unsigned.assign.always_ff.always_comb.always_latch.always.initial.final.if.else.for.foreach.while.repeat.forever.case.casez.casex.endcase.default.return.break.continue.begin.end.generate.endgenerate.posedge.negedge.edge.or.and.not.unique.priority.void.new.this.super.class.endclass.extends.virtual.const.static.automatic.assert.property.endproperty.sequence.endsequence`.split(`.`),typeKeywords:[`byte`,`shortint`,`int`,`longint`,`integer`,`time`,`real`,`shortreal`,`realtime`,`string`,`event`,`chandle`],operators:`=.==.!=.===.!==.<.>.<=.>=.+.-.*./.%.&.|.^.~.<<.>>.<<<.>>>.&&.||.!.->.++.--.+=.-=.*=./=.%=.&=.|=.^=.<<=.>>=`.split(`.`),symbols:/[=><!~?:&|+\-*/^%]+/,tokenizer:{root:[[/[a-zA-Z_]\w*/,{cases:{"@keywords":`keyword`,"@typeKeywords":`type`,"@default":`identifier`}}],[/\$[a-zA-Z_]\w*/,`annotation`],[/`[a-zA-Z_]\w*/,`annotation`],[/[{}()[\]]/,`@brackets`],[/@symbols/,{cases:{"@operators":`operator`,"@default":``}}],[/\d[\d_]*(?:'[sS]?[bodhBODH][0-9a-fA-FxzXZ_?]+)?/,`number`],[/' [sS]?[bodhBODH][0-9a-fA-FxzXZ_?]+/,`number`],[/"([^"\\]|\\.)*$/,`string.invalid`],[/"/,{token:`string.quote`,bracket:`@open`,next:`@string`}],[/\/\/.*$/,`comment`],[/\/\*/,`comment`,`@comment`]],string:[[/[^\\"]+/,`string`],[/"/,{token:`string.quote`,bracket:`@close`,next:`@pop`}]],comment:[[/[^/*]+/,`comment`],[/\*\//,`comment`,`@pop`],[/[/*]/,`comment`]]}}),o.registerCompletionItemProvider(`systemverilog`,{provideCompletionItems(e,t){let n=e.getWordUntilPosition(t),r={startLineNumber:t.lineNumber,endLineNumber:t.lineNumber,startColumn:n.startColumn,endColumn:n.endColumn};return{suggestions:[{label:`module`,insertText:`module \${1:Name} (
    \${2}
);
    \${0}
endmodule`,detail:`Module declaration (ANSI header)`},{label:`always_ff`,insertText:`always_ff @(posedge \${1:clk} or negedge \${2:rst_n}) begin
    if (!\${2:rst_n}) begin
        \${3}
    end else begin
        \${0}
    end
end`,detail:`Sequential block`},{label:`always_comb`,insertText:`always_comb begin
    \${0}
end`,detail:`Combinational block`},{label:`assign`,insertText:"assign ${1:out} = ${0};",detail:`Continuous assignment`}].map(e=>({label:e.label,kind:o.CompletionItemKind.Snippet,insertText:e.insertText,insertTextRules:o.CompletionItemInsertTextRule.InsertAsSnippet,detail:e.detail,range:r}))}}}),o.registerCompletionItemProvider(`veryl`,{provideCompletionItems(e,t){let n=e.getWordUntilPosition(t),r={startLineNumber:t.lineNumber,endLineNumber:t.lineNumber,startColumn:n.startColumn,endColumn:n.endColumn};return{suggestions:[...[{label:`module`,insertText:`module \${1:Name} (
    \${2}
) {
    \${0}
}`,detail:`Module declaration`},{label:`always_ff`,insertText:`always_ff (\${1:clk}, \${2:rst}) {
    if_reset {
        \${3}
    } else {
        \${0}
    }
}`,detail:`Sequential block`},{label:`always_comb`,insertText:`always_comb {
    \${0}
}`,detail:`Combinational block`},{label:`assign`,insertText:"assign ${1:out} = ${0};",detail:`Continuous assignment`},{label:`if_reset`,insertText:`if_reset {
    \${1}
} else {
    \${0}
}`,detail:`Reset branch`}].map(e=>({label:e.label,kind:o.CompletionItemKind.Snippet,insertText:e.insertText,insertTextRules:o.CompletionItemInsertTextRule.InsertAsSnippet,detail:e.detail,range:r}))]}}}),i.defineTheme(`celox-dark`,{base:`vs-dark`,inherit:!0,rules:[{token:`keyword`,foreground:`c678dd`},{token:`type`,foreground:`e5c07b`},{token:`number`,foreground:`d19a66`},{token:`string`,foreground:`98c379`},{token:`comment`,foreground:`5c6370`,fontStyle:`italic`},{token:`operator`,foreground:`56b6c2`},{token:`annotation`,foreground:`61afef`}],colors:{"editor.background":`#0d1117`,"editor.foreground":`#c9d1d9`}}),document.getElementById(`app`).innerHTML=`
<style>
  * { box-sizing: border-box; margin: 0; padding: 0; }
  body { font-family: system-ui, sans-serif; background: #1a1a2e; color: #e0e0e0; overflow: hidden; }
  header { background: #16213e; padding: 8px 20px; display: flex; align-items: center; gap: 12px; border-bottom: 1px solid #0f3460; height: 42px; }
  header h1 { font-size: 1.1rem; color: #e94560; }
  select, button { padding: 4px 10px; border-radius: 4px; border: 1px solid #0f3460; background: #1a1a2e; color: #e0e0e0; font-size: 0.85rem; cursor: pointer; }
  button { background: #e94560; color: #fff; border-color: #e94560; font-weight: 600; }
  button:hover { background: #c73e54; }
  button:disabled { opacity: 0.5; cursor: not-allowed; }
  button.btn-secondary { background: #1a1a2e; color: #c9d1d9; border-color: #0f3460; font-weight: 500; }
  button.btn-secondary:hover { background: #0f3460; }
  .status { margin-left: auto; font-size: 0.8rem; color: #888; }
  .panels { display: grid; grid-template-columns: 1fr 1fr; height: calc(100vh - 42px); }
  .panel { display: flex; flex-direction: column; border: 1px solid #0f3460; overflow: hidden; }
  .tab-bar { display: flex; background: #16213e; border-bottom: 1px solid #0f3460; flex-shrink: 0; overflow-x: auto; }
  .tab-bar::-webkit-scrollbar { height: 0; }
  .tab { padding: 5px 14px; font-size: 0.75rem; font-family: system-ui, sans-serif; color: #666; cursor: pointer; border-right: 1px solid #0f3460; white-space: nowrap; display: flex; align-items: center; gap: 6px; user-select: none; }
  .tab:hover { background: #1a1a2e; color: #999; }
  .tab.active { background: #0d1117; color: #c9d1d9; }
  .tab .folder { color: #555; }
  .tab .tab-close { display: inline-flex; align-items: center; justify-content: center; width: 14px; height: 14px; border-radius: 3px; font-size: 0.65rem; color: #555; cursor: pointer; margin-left: 4px; line-height: 1; }
  .tab .tab-close:hover { background: #e9456040; color: #f85149; }
  .tab-add { padding: 5px 10px; font-size: 0.85rem; color: #555; cursor: pointer; border-right: none; display: flex; align-items: center; user-select: none; flex-shrink: 0; }
  .tab-add:hover { color: #c9d1d9; background: #1a1a2e; }
  .tab-rename { background: #0d1117; color: #c9d1d9; border: 1px solid #e94560; outline: none; font-size: 0.75rem; font-family: system-ui, sans-serif; padding: 0 4px; width: 160px; }
  .editor-container { flex: 1; }
  .panel-hdr { background: #16213e; padding: 3px 10px; font-size: 0.7rem; font-weight: 600; color: #666; text-transform: uppercase; letter-spacing: 0.05em; flex-shrink: 0; }
  #console { flex: 1; background: #0d1117; color: #c9d1d9; padding: 8px 10px; font-family: 'Fira Code', monospace; font-size: 0.8rem; line-height: 1.4; overflow-y: auto; white-space: pre-wrap; }
  .log-info { color: #58a6ff; } .log-warn { color: #d29922; } .log-error { color: #f85149; } .log-success { color: #3fb950; }
  .right-tabs { display: flex; background: #16213e; border-bottom: 1px solid #0f3460; flex-shrink: 0; }
  .right-tab { padding: 4px 14px; font-size: 0.7rem; font-weight: 600; color: #666; text-transform: uppercase; letter-spacing: 0.05em; cursor: pointer; user-select: none; border-right: 1px solid #0f3460; }
  .right-tab:hover { color: #999; }
  .right-tab.active { background: #0d1117; color: #c9d1d9; }
  .right-content { display: none; flex: 1; overflow: hidden; }
  .right-content.active { display: flex; flex-direction: column; }
  #waveform-toolbar { display: flex; gap: 4px; padding: 3px 8px; background: #16213e; border-bottom: 1px solid #0f3460; flex-shrink: 0; }
  #waveform-toolbar select { font-size: 0.7rem; padding: 2px 6px; max-width: 260px; }
  #waveform-toolbar button { font-size: 0.7rem; padding: 2px 8px; background: #1a1a2e; color: #c9d1d9; border-color: #0f3460; font-weight: 400; }
  #waveform-toolbar button:hover { background: #0f3460; }
  #waveform-container { flex: 1; overflow: hidden; }
  .wv-badge { display: none; font-size: 0.55rem; background: #3fb950; color: #0d1117; border-radius: 6px; padding: 0 4px; margin-left: 4px; font-weight: 700; }
  .wv-badge.visible { display: inline; }
</style>
<header>
  <h1>Celox Playground</h1>
  <select id="examples"><option value="">-- Example --</option><option value="adder">Adder</option><option value="counter">Counter (Simulator)</option><option value="counter_sim">Counter (Simulation)</option><option value="counter_vcd">Counter (Waveform)</option><option value="four_state">4-State</option><option value="sv_adder">SV: Adder</option><option value="sv_counter">SV: Counter (Simulation)</option><option value="sv_counter_vcd">SV: Counter (Waveform)</option><option value="sv_alu">SV: ALU</option><option value="sv_tb_veryl">TB: SV testbench + Veryl Counter</option><option value="sv_tb_standalone">TB: Pure SV Counter (No TS)</option></select>
  <select id="run-target"></select>
  <input id="run-args" type="text" placeholder="vitest args (e.g. --grep &quot;add&quot;)" style="width: 180px; font-size: 0.8rem;" />
  <button id="run" disabled>Run</button>
  <button id="share" class="btn-secondary" title="Copy shareable link to this playground">Share</button>
  <span class="status" id="status">Loading WASM…</span>
</header>
<div class="panels">
  <div class="panel">
    <div class="tab-bar" id="tab-bar"></div>
    <div class="editor-container" id="editor"></div>
  </div>
  <div class="panel">
    <div class="right-tabs">
      <div class="right-tab active" data-tab="console">Console</div>
      <div class="right-tab" data-tab="waveform">Waveform<span class="wv-badge" id="wv-badge"></span></div>
    </div>
    <div id="console-panel" class="right-content active">
      <div id="console"></div>
    </div>
    <div id="waveform-panel" class="right-content">
      <div id="waveform-toolbar">
        <select id="wv-trace-select"></select>
        <button id="wv-zoom-in">Zoom +</button>
        <button id="wv-zoom-out">Zoom -</button>
        <button id="wv-fit">Fit</button>
        <button id="wv-download">Download VCD</button>
      </div>
      <div id="waveform-container"></div>
    </div>
  </div>
</div>`;var pO=document.getElementById(`console`),mO=document.getElementById(`run`),hO=document.getElementById(`share`),gO=document.getElementById(`status`),_O=document.getElementById(`examples`),vO=document.getElementById(`run-target`),yO=document.getElementById(`run-args`),bO=document.getElementById(`tab-bar`),xO=document.getElementById(`console-panel`),SO=document.getElementById(`waveform-panel`),CO=document.getElementById(`wv-badge`);function wO(e,t=``){let n=document.createElement(`span`);t&&(n.className=t),n.textContent=`${e}
`,pO.appendChild(n),pO.scrollTop=pO.scrollHeight}var TO=document.querySelectorAll(`.right-tab`);function EO(e){for(let t of TO)t.classList.toggle(`active`,t.dataset.tab===e);xO.classList.toggle(`active`,e===`console`),SO.classList.toggle(`active`,e===`waveform`),e===`waveform`&&ek.render()}for(let e of TO)e.addEventListener(`click`,()=>EO(e.dataset.tab));var ek=new lO(document.getElementById(`waveform-container`)),tk=document.getElementById(`wv-trace-select`),nk=[],rk=null,ik=[],ak=[];function ok(e){ak.length>0&&(nk.push({label:e,trace:{signals:[...ik],snapshots:ak}}),ak=[])}function sk(e){e<0||e>=nk.length||(rk=nk[e].trace,ek.setTrace(rk),tk.value=String(e))}document.getElementById(`wv-zoom-in`).addEventListener(`click`,()=>ek.zoomIn()),document.getElementById(`wv-zoom-out`).addEventListener(`click`,()=>ek.zoomOut()),document.getElementById(`wv-fit`).addEventListener(`click`,()=>ek.fit()),tk.addEventListener(`change`,()=>sk(Number(tk.value))),document.getElementById(`wv-download`).addEventListener(`click`,()=>{if(!rk)return;let e=gD(rk),t=new Blob([e],{type:`text/plain`}),n=URL.createObjectURL(t),r=document.createElement(`a`);r.href=n,r.download=`${(tk.selectedOptions[0]?.textContent??`dump`).replace(/[^a-zA-Z0-9_-]/g,`_`)}.vcd`,r.click(),URL.revokeObjectURL(n)});var ck={theme:`celox-dark`,fontSize:13,fontFamily:`'Fira Code', monospace`,minimap:{enabled:!1},scrollBeyondLastLine:!1,automaticLayout:!0,tabSize:4,padding:{top:8}},lk=u;lk.typescriptDefaults.setEagerModelSync(!0);var uk=function(e){return{target:S0(e.ScriptTarget,[`ES2022`,`ES2021`,`ES2020`]),module:S0(e.ModuleKind,[`ES2022`,`ES2020`,`ESNext`]),moduleResolution:S0(e.ModuleResolutionKind,[`Bundler`,`NodeNext`,`Node16`,`NodeJs`,`Node`]),lib:[...C0],allowArbitraryExtensions:!0,esModuleInterop:!0,skipLibCheck:!0,strict:!0,noEmit:!0,rootDirs:[`file:///src`,`file:///test`,`file:///.celox/src`],paths:{"@celox-sim/celox":[`file:///node_modules/@celox-sim/celox/index.d.ts`],"@celox-sim/celox/*":[`file:///node_modules/@celox-sim/celox/*.d.ts`,`file:///node_modules/@celox-sim/celox/dist/*.d.ts`]}}}(lk);lk.typescriptDefaults.setCompilerOptions(uk),lk.javascriptDefaults.setCompilerOptions(uk),lk.typescriptDefaults.setDiagnosticsOptions({noSemanticValidation:!1,noSyntaxValidation:!1});var dk=i.create(document.getElementById(`editor`),{...ck,language:`veryl`,value:``}),fk=new Map,pk=null;function mk(e,t){let r=fk.get(e);if(r)return r.model.setValue(t),r;let a=d0(e)?l0(e)?`systemverilog`:u0(e)?`veryl`:`plaintext`:e.endsWith(`.ts`)||e.endsWith(`.tsx`)?`typescript`:e.endsWith(`.js`)?`javascript`:e.endsWith(`.toml`)?`toml`:`plaintext`,o=n.parse(`file:///${e}`),s=i.createModel(t,a,o),c={path:e,model:s,viewState:null};return fk.set(e,c),(a===`veryl`||a===`systemverilog`)&&s.onDidChangeContent(()=>uA()),c}function hk(e){return fk.get(e)??null}function gk(){for(let e of fk.values())e.model.dispose();fk.clear(),pk=null}function _k(e){let t=fk.get(e);if(t){if(t.model.dispose(),fk.delete(e),pk===e){let e=[...fk.keys()];if(pk=e.length>0?e[e.length-1]:null){let e=fk.get(pk);dk.setModel(e.model),e.viewState&&dk.restoreViewState(e.viewState)}else dk.setModel(null)}yk()}}function vk(e){let t=fk.get(e);if(t){if(pk){let e=fk.get(pk);e&&(e.viewState=dk.saveViewState())}pk=e,dk.setModel(t.model),t.viewState&&dk.restoreViewState(t.viewState),dk.focus(),yk()}}function yk(){bO.innerHTML=``;for(let[e]of fk){let t=document.createElement(`div`);t.className=`tab${e===pk?` active`:``}`;let n=e.lastIndexOf(`/`);if(n>=0){let r=document.createElement(`span`);r.className=`folder`,r.textContent=e.substring(0,n+1),t.appendChild(r),t.appendChild(document.createTextNode(e.substring(n+1)))}else t.textContent=e;let r=document.createElement(`span`);r.className=`tab-close`,r.textContent=`×`,r.title=`Close`,r.addEventListener(`click`,t=>{t.stopPropagation(),_k(e)}),t.appendChild(r),t.addEventListener(`click`,()=>vk(e)),t.addEventListener(`dblclick`,n=>{n.stopPropagation(),Sk(e,t)}),bO.appendChild(t)}let e=document.createElement(`div`);e.className=`tab-add`,e.textContent=`+`,e.title=`New file`,e.addEventListener(`click`,wk),bO.appendChild(e),xk()}function bk(e){return/\.test\.[tj]sx?$/.test(e)}function xk(){let e=vO.value;vO.innerHTML=``;let t=[];for(let[e]of fk)bk(e)&&t.push(e);if(t.length>0){let e=document.createElement(`option`);e.value=`*`,e.textContent=`All tests`,vO.appendChild(e);for(let e of t){let t=document.createElement(`option`);t.value=e,t.textContent=e,vO.appendChild(t)}}for(let e of t2(eA())){let t=document.createElement(`option`);t.value=Ey(e),t.textContent=`SV TB: ${e}`,vO.appendChild(t)}e&&[...vO.options].some(t=>t.value===e)&&(vO.value=e)}function Sk(e,t){let n=document.createElement(`input`);n.className=`tab-rename`,n.value=e;let r=e.lastIndexOf(`/`);t.innerHTML=``,t.appendChild(n),n.focus(),n.setSelectionRange(r+1,e.length);let i=()=>{let t=n.value.trim();t&&t!==e?Ck(e,t):yk()};n.addEventListener(`blur`,i),n.addEventListener(`keydown`,e=>{e.key===`Enter`&&(e.preventDefault(),n.blur()),e.key===`Escape`&&(n.removeEventListener(`blur`,i),yk())})}function Ck(e,t){if(fk.has(t)){yk();return}let n=fk.get(e);if(!n){yk();return}let r=n.model.getValue(),i=n.viewState,a=pk===e;n.model.dispose(),fk.delete(e);let o=mk(t,r);o.viewState=i,a&&(pk=t,dk.setModel(o.model),o.viewState&&dk.restoreViewState(o.viewState)),yk()}function wk(){let e=document.createElement(`input`);e.className=`tab-rename`,e.value=`src/`,e.placeholder=`path/to/file.veryl or file.sv`;let t=bO.querySelector(`.tab-add`);bO.insertBefore(e,t),e.focus(),e.setSelectionRange(e.value.length,e.value.length);let n=()=>{let t=e.value.trim();t&&!fk.has(t)?(mk(t,``),vk(t)):yk()};e.addEventListener(`blur`,n),e.addEventListener(`keydown`,t=>{t.key===`Enter`&&(t.preventDefault(),e.blur()),t.key===`Escape`&&(e.removeEventListener(`blur`,n),yk())})}lk.typescriptDefaults.addExtraLib(`
declare module "vitest" {
  export function describe(name: string, fn: () => void): void;
  export namespace describe { export function skip(name: string, fn: () => void): void; }
  export function it(name: string, fn: () => void | Promise<void>): void;
  export namespace it { export function skip(name: string, fn: () => void | Promise<void>): void; }
  export const test: typeof it;
  export function beforeEach(fn: () => void | Promise<void>): void;
  export function afterEach(fn: () => void | Promise<void>): void;
  export function beforeAll(fn: () => void | Promise<void>): void;
  export function afterAll(fn: () => void | Promise<void>): void;
  interface Assertion<T = any> {
    toBe(expected: T): void;
    toEqual(expected: T): void;
    toStrictEqual(expected: T): void;
    toBeTruthy(): void;
    toBeFalsy(): void;
    toBeNull(): void;
    toBeUndefined(): void;
    toBeDefined(): void;
    toBeNaN(): void;
    toBeGreaterThan(expected: number | bigint): void;
    toBeGreaterThanOrEqual(expected: number | bigint): void;
    toBeLessThan(expected: number | bigint): void;
    toBeLessThanOrEqual(expected: number | bigint): void;
    toContain(expected: any): void;
    toHaveLength(expected: number): void;
    toMatch(expected: string | RegExp): void;
    toThrow(expected?: string | RegExp): void;
    toThrowError(expected?: string | RegExp): void;
    toHaveProperty(key: string, value?: any): void;
    not: Assertion<T>;
  }
  export function expect<T>(actual: T): Assertion<T>;
}
`,`file:///vitest.d.ts`),lk.typescriptDefaults.addExtraLib(`
interface TimedTestbenchOptions {
  maxSteps?: number;
  fourState?: boolean;
}
interface TimedTestbenchResult {
  passed: boolean;
  finished: boolean;
  time: number;
  signals: Record<string, string>;
  signalMasks: Record<string, string>;
  output: string[];
  error: string | null;
}
declare const TimedTestbench: {
  run(top: string, options?: TimedTestbenchOptions): Promise<TimedTestbenchResult>;
};
`,`file:///timed-testbench.d.ts`);var Tk=Object.assign({"../../celox/dist/checkpoint.d.ts":`/**
 * Saved simulation state.
 *
 * A checkpoint wraps the opaque state saved by the native or WASM handle.
 * It can be restored any number of times, into the simulator that created it
 * or into another one created from the same design.
 */
import type { NativeCheckpoint, NativeSimulationCheckpoint } from "./types.js";
/** Saved state of a \`Simulator\`, created by \`Simulator.checkpoint()\`. */
export declare class SimulatorCheckpoint {
    /** @internal */
    readonly _native: NativeCheckpoint;
    /** @internal */
    constructor(native: NativeCheckpoint);
    /** Size of the saved design state in bytes. */
    get stateSize(): number;
}
/**
 * Saved state of a \`Simulation\`, created by \`Simulation.checkpoint()\`:
 * the design state together with simulation time, clocks and pending events.
 */
export declare class SimulationCheckpoint {
    /** @internal */
    readonly _native: NativeSimulationCheckpoint;
    /** @internal */
    constructor(native: NativeSimulationCheckpoint);
    /** Simulation time at which the checkpoint was taken. */
    get time(): number;
    /** Size of the saved design state in bytes. */
    get stateSize(): number;
}
//# sourceMappingURL=checkpoint.d.ts.map`,"../../celox/dist/dut.d.ts":`/**
 * DUT (Device Under Test) accessor factory.
 *
 * Builds a plain object with Object.defineProperty getter/setters that
 * read and write directly via DataView on a SharedArrayBuffer.
 * No Proxy is used — every port becomes a concrete property whose
 * accessors are fully visible to V8 inline caches.
 */
import type { HierarchyNode } from "./napi-helpers.js";
import type { NativeHandle, PortInfo, SignalLayout } from "./types.js";
type DutHandle = Pick<NativeHandle, "evalComb" | "encodeString" | "decodeString">;
/**
 * Mutable state shared between the DUT accessor and its owning
 * Simulator/Simulation instance.  The Simulator clears \`dirty\` after
 * tick()/runUntil(); the DUT sets it on any input write and checks it
 * before any output read.
 * @internal
 */
export interface DirtyState {
    dirty: boolean;
    /**
     * An input was written since the timed scheduler last heard of it; a
     * combinational settle for a read does not clear it.
     */
    written?: boolean;
    disposed?: boolean;
}
/**
 * Create a DUT accessor object with defineProperty-based getters/setters.
 *
 * @param buffer    SharedArrayBuffer from NAPI create()
 * @param layout    Per-signal byte layout within the buffer
 * @param portDefs  Port metadata from the ModuleDefinition
 * @param handle    Native handle (for evalComb calls)
 * @param state     Shared dirty-tracking state
 * @param hierarchy Optional hierarchy node for child instance access
 */
export declare function createDut<P>(buffer: ArrayBuffer | SharedArrayBuffer, layout: Record<string, SignalLayout>, portDefs: Record<string, PortInfo>, handle: DutHandle, state: DirtyState, hierarchy?: HierarchyNode): P;
/**
 * Create a child instance DUT accessor from a HierarchyNode.
 * Recursively creates accessors for the child's signals and its own children.
 */
export declare function createChildDut(buffer: ArrayBuffer | SharedArrayBuffer, hierarchy: HierarchyNode, handle: DutHandle, state: DirtyState): object;
/**
 * Read the raw 4-state (value, mask) pair for a signal.
 * Mask bits set to 1 indicate X.
 */
export declare function readFourState(buffer: ArrayBuffer | SharedArrayBuffer, sig: SignalLayout): [value: bigint, mask: bigint];
export {};
//# sourceMappingURL=dut.d.ts.map`,"../../celox/dist/handle-ownership.d.ts":`/** Release a factory-created handle if ownership cannot reach its wrapper. */
export declare function withOwnedHandle<T>(handle: {
    dispose(): void;
}, construct: () => T): T;
//# sourceMappingURL=handle-ownership.d.ts.map`,"../../celox/dist/index.d.ts":`/**
 * @celox-sim/celox
 *
 * TypeScript runtime for Celox HDL simulation.
 * Provides zero-FFI signal I/O via SharedArrayBuffer + DataView,
 * with NAPI calls only for control operations (tick, runUntil, etc.).
 *
 * @packageDocumentation
 */
export { SimulationCheckpoint, SimulatorCheckpoint } from "./checkpoint.js";
/** @internal */
export type { DirtyState } from "./dut.js";
/** @internal */
export { createChildDut, createDut, readFourState } from "./dut.js";
/** @internal */
export type { HierarchyNode, RawNapiAddon, RawNapiSimulationHandle, RawNapiSimulatorHandle, } from "./napi-helpers.js";
/** @internal */
export { buildNapiOpts, buildPortsFromLayout, clearJitCache, coverageDatabaseToReport, createSimulationBridge, createSimulatorBridge, diffCoverageDatabases, loadNativeAddon, mergeCoverageDatabases, parseHierarchyLayout, parseNapiLayout, parseSignalPath, wrapDirectSimulationHandle, wrapDirectSimulatorHandle, } from "./napi-helpers.js";
export { Simulation } from "./simulation.js";
export { Simulator } from "./simulator.js";
export type { InjectedTbComponent, RunTestOptions, TbComponentContext, TbComponentDefinition, TbComponentEffects, TbFourStateValue, TbMethodArgument, TbMethodDefinition, TbMethodResult, TbOutputValue, TbParameter, TbPort, } from "./testbench.js";
export { defineTbComponent, runTest, runTestFromProject, runTestWithFrontendArtifact, } from "./testbench.js";
/** @internal */
export type { AssertionSite, BinReport, ClockEdge, CoverageDatabase, CoverageDbBin, CoverageDbCrossDim, CoverageDbCrossShape, CoverageDbDiff, CoverageDbGroup, CoverageDbGroupDiff, CoverageDbInstance, CoverageDbItem, CoverageDbItemDiff, CoverageDbRun, CoverageReport, CovergroupInstanceReport, CovergroupReport, CoverItemReport, CreateResult, EventHandle, FourStateSignalValue, FourStateValue, FrontendSimulatorHandle, LoopBreak, ModuleDefinition, NativeCheckpoint, NativeFrontendSimulatorHandle, NativeHandle, NativeSimulationCheckpoint, NativeSimulationHandle, NativeSimulatorHandle, ParamOverride, PortInfo, Report, RuntimeEvent, Severity, SignalLayout, SimulatorOptions, SourceFile, TrueLoopSpec, WasmFrontendSimulatorHandle, } from "./types.js";
export { FourState, isFourStateValue, SimulationTimeoutError, X, Z, } from "./types.js";
/** @internal */
export type { RawWasmSimulatorHandle, WasmBridgeResult, } from "./wasm-bridge.js";
export { createWasmSimulatorBridge, createWasmSimulatorBridgeAsync, isWasmHandle, } from "./wasm-bridge.js";
//# sourceMappingURL=index.d.ts.map`,"../../celox/dist/napi-bridge.d.ts":`/**
 * Backward-compatibility re-exports from napi-helpers.ts.
 *
 * New code should import from "./napi-helpers.js" directly.
 */
export { createSimulationBridge, createSimulatorBridge, type RawNapiAddon, type RawNapiSimulationHandle, type RawNapiSimulatorHandle, } from "./napi-helpers.js";
//# sourceMappingURL=napi-bridge.d.ts.map`,"../../celox/dist/napi-helpers.d.ts":`import type { StringHeapAccess } from "./types.js";
/**
 * NAPI helper utilities for the @celox-sim/celox TypeScript runtime.
 *
 * Provides reusable functions for:
 *   - Loading the native addon
 *   - Parsing NAPI layout JSON into SignalLayout
 *   - Building PortInfo from NAPI layout (auto-detect ports)
 *   - Wrapping NAPI handles with zero-copy direct operations
 *   - Creating bridge functions for Simulator.create() / Simulation.create()
 */
import type { NativeCreateSimulationFn } from "./simulation.js";
import type { NativeCreateFn } from "./simulator.js";
import type { CoverageDatabase, CoverageDbDiff, CoverageReport, FrontendSimulatorHandle, NativeFrontendSimulatorHandle, NativeSimulationCheckpoint, NativeSimulationHandle, NativeSimulatorHandle, PortInfo, RuntimeEvent, SignalLayout, SimulatorOptions } from "./types.js";
export type RawNapiSimulatorHandle = FrontendSimulatorHandle;
export interface RawNapiSimulationHandle extends StringHeapAccess {
    readonly layoutJson: string;
    readonly eventsJson: string;
    readonly hierarchyJson: string;
    readonly warningsJson: string;
    readonly stableSize: number;
    readonly totalSize: number;
    readonly defaultMaxSteps: number | null;
    addClock(eventId: number, period: number, initialDelay: number): void;
    schedule(eventId: number, time: number, value: number): void;
    runUntil(endTime: number): void;
    runUntilBounded?(endTime: number, maxSteps: number): boolean;
    noteHostWrites?(): void;
    step(): number | null;
    time(): number;
    nextEventTime(): number | null;
    /** Whether a process requested the end of the simulation. */
    isFinished?(): boolean;
    /** Whether the last step or run returned early at \`$stop\`. */
    isStopped?(): boolean;
    evalComb(): void;
    dump(timestamp: number): void;
    sharedMemory(): Uint8Array;
    checkpoint?(): NativeSimulationCheckpoint;
    restore?(checkpoint: NativeSimulationCheckpoint): void;
    saveState?(): Uint8Array;
    loadState?(bytes: Uint8Array): void;
    clockPeriods?(): {
        eventId: number;
        period: number;
    }[];
    switchVcd?(path: string): void;
    drainRuntimeEvents?(): RawRuntimeEvent[];
    setFailOn?(severity: string | null): void;
    /** The coverage report as JSON (\`celox::CoverageReport\`). */
    coverageJson?(): string;
    /** The coverage database as JSON (\`celox::CoverageDatabase\`). */
    coverageDbJson?(): string;
    /** Save the coverage database to \`path\`. */
    saveCoverageDb?(path: string): void;
    /** Load and merge a coverage database from \`path\`. */
    loadCoverageDb?(path: string): void;
    /** Load and merge a coverage database from JSON. */
    loadCoverageDbJson?(json: string): void;
    /** Configure the auto-saved coverage database path. */
    setCoverageDbName?(path: string): void;
    dispose(): void;
}
/** A runtime event as the addon returns it: absent fields are null. */
export interface RawRuntimeEvent {
    kind: string;
    message?: Uint8Array | null;
    severity?: string | null;
    time?: number | null;
    scope?: string | null;
    file?: string | null;
    line?: number | null;
    assertion?: {
        label?: string | null;
        directive: string;
        deferral: string;
        outcome: string;
    } | null;
    count?: number | null;
}
/** Convert an addon event to a \`RuntimeEvent\`, dropping absent fields. */
export declare function runtimeEvent(raw: RawRuntimeEvent): RuntimeEvent;
export interface NapiFalseLoop {
    from: NapiSignalPath;
    to: NapiSignalPath;
}
export interface NapiTrueLoop {
    from: NapiSignalPath;
    to: NapiSignalPath;
    maxIter: number;
}
export interface NapiSignalPath {
    instancePath: NapiInstanceSegment[];
    varPath: string[];
}
export interface NapiInstanceSegment {
    name: string;
    index: number;
}
export interface NapiParamOverride {
    name: string;
    value: number;
}
export interface NapiOptions {
    plusargs?: string[];
    fourState?: boolean;
    allowInferredLatches?: boolean;
    strict?: boolean;
    vcd?: string;
    fst?: string;
    optLevel?: string;
    passOverrides?: string[];
    craneliftOptLevel?: string;
    regallocAlgorithm?: string;
    enableAliasAnalysis?: boolean;
    enableVerifier?: boolean;
    falseLoops?: NapiFalseLoop[];
    trueLoops?: NapiTrueLoop[];
    clockType?: string;
    resetType?: string;
    extraSource?: string;
    parameters?: NapiParamOverride[];
    deadStorePolicy?: string;
    threads?: number;
    compileThreads?: number;
    directJit?: boolean;
}
export interface NapiSourceFile {
    content: string;
    path: string;
}
export interface NapiAssertionResult {
    passed: boolean;
    /** Byte-exact HDL assertion output. Decode explicitly when text is needed. */
    message?: Uint8Array;
    file?: string;
    line?: number;
    column?: number;
}
export interface NapiTestResult {
    passed: boolean;
    assertions: NapiAssertionResult[];
    error?: string;
}
export interface NapiInjectedValue {
    name?: string;
    bits?: bigint;
    maskXz?: bigint;
    width?: number;
    stringValue?: string;
}
export interface NapiInjectedPort {
    name: string;
    direction: string;
    role?: string;
    width: number;
}
export interface NapiInjectedCall {
    instance: string;
    phase: string;
    method?: string;
    inputs: NapiInjectedValue[];
    params: NapiInjectedValue[];
    ports: NapiInjectedPort[];
    args: NapiInjectedValue[];
    cycle: bigint;
    time: bigint;
    seed: bigint;
    firedClock?: string;
    fourState: boolean;
}
export interface NapiInjectedResult {
    outputs?: NapiInjectedValue[];
    returnValue?: NapiInjectedValue;
    failures?: string[];
    logs?: string[];
    finish?: boolean;
}
export interface NapiInjectedComponent {
    name: string;
    manifest: string;
    handler(call: NapiInjectedCall): NapiInjectedResult;
}
export interface NapiInjectedManifest {
    name: string;
    manifest: string;
}
export interface RawNapiAddon {
    NativeSimulatorHandle: {
        new (sources: NapiSourceFile[], top: string, options?: NapiOptions): RawNapiSimulatorHandle;
        fromProject(projectPath: string, top: string, options?: NapiOptions): RawNapiSimulatorHandle;
        fromFrontendArtifact(artifactJson: string, options?: NapiOptions): RawNapiSimulatorHandle;
        /**
         * Create a tiered simulator: interprets immediately while the
         * compiled tier is prepared on a background thread. Optional —
         * absent on addons built before tiering was exposed.
         */
        newTiered?(sources: NapiSourceFile[], top: string, options?: NapiOptions): RawNapiSimulatorHandle;
        /**
         * Tiered counterpart of \`fromProject\`. Optional — absent on addons
         * built before tiering was exposed.
         */
        newTieredFromProject?(projectPath: string, top: string, options?: NapiOptions): RawNapiSimulatorHandle;
    };
    NativeSimulationHandle?: {
        new (sources: NapiSourceFile[], top: string, options?: NapiOptions): RawNapiSimulationHandle;
        fromProject(projectPath: string, top: string, options?: NapiOptions): RawNapiSimulationHandle;
        fromFrontendArtifact(artifactJson: string, options?: NapiOptions): RawNapiSimulationHandle;
    };
    genTs(projectPath: string, components?: NapiInjectedManifest[]): string;
    genTsFromSource(sources: NapiSourceFile[], components?: NapiInjectedManifest[]): string;
    clearJitCache(): void;
    mergeCoverageDbsJson?(jsons: string[]): string;
    coverageDbToReportJson?(json: string): string;
    diffCoverageDbsJson?(baseJson: string, headJson: string): string;
    runTest(sources: NapiSourceFile[], top: string, options?: NapiOptions, components?: NapiInjectedComponent[]): NapiTestResult;
    runTestWithFrontendArtifact(artifactJson: string, sources: NapiSourceFile[], top: string, options?: NapiOptions, components?: NapiInjectedComponent[]): NapiTestResult;
    runTestFromProject(projectPath: string, top: string, options?: NapiOptions, components?: NapiInjectedComponent[]): NapiTestResult;
}
/**
 * Load the native NAPI addon.
 *
 * Resolution: \`@celox-sim/celox-napi\` package (works both in workspace dev
 * and when installed from npm — napi-rs generated index.js handles platform
 * detection). An explicit path can override this.
 *
 * @param addonPath  Explicit path to the \`.node\` file (overrides auto-detection).
 */
export declare function loadNativeAddon(addonPath?: string): RawNapiAddon;
/**
 * Parse a signal path string into instance-path + var-path components.
 *
 * Format: \`instanceSeg1.instanceSeg2:varSeg1.varSeg2\`
 *   - \`:\` separates instance path from variable path
 *   - Without \`:\`, the whole string is the variable path
 *   - Instance segments may include \`[N]\` array indices
 *
 * Examples:
 *   - \`"v"\` → { instancePath: [], varPath: ["v"] }
 *   - \`"p2:i"\` → { instancePath: [{name:"p2",index:0}], varPath: ["i"] }
 *   - \`"a.b[3]:x.y"\` → { instancePath: [{name:"a",index:0},{name:"b",index:3}], varPath: ["x","y"] }
 */
export declare function parseSignalPath(path: string): NapiSignalPath;
/**
 * Build NapiOptions from SimulatorOptions.
 * Returns \`undefined\` when no options are set (to skip the NAPI options arg).
 */
export declare function buildNapiOpts(options?: SimulatorOptions): NapiOptions | undefined;
/**
 * Parse the NAPI layout JSON into SignalLayout records.
 * Returns both the full layout (with type_kind for port detection) and
 * the storage layout used by the DUT accessors.
 */
export declare function parseNapiLayout(json: string): {
    signals: Record<string, SignalLayout & {
        typeKind: string;
        arrayDims?: number[];
        associatedClock?: string;
    }>;
    forDut: Record<string, SignalLayout>;
};
/**
 * Recover 4-state flags for wasm32 layout JSON emitted by older addons.
 *
 * Older wasm artifacts reported \`is_4state: false\` for every signal even when
 * the simulator was created with \`fourState: true\`. In that case, infer the
 * flag from \`typeKind\` so JS-side DUT access continues to work.
 */
export declare function recoverWasmFourStateLayout(layout: {
    signals: Record<string, SignalLayout & {
        typeKind: string;
        arrayDims?: number[];
        associatedClock?: string;
    }>;
    forDut: Record<string, SignalLayout>;
}): {
    signals: Record<string, SignalLayout & {
        typeKind: string;
        arrayDims?: number[];
        associatedClock?: string;
    }>;
    forDut: Record<string, SignalLayout>;
};
/**
 * Build PortInfo records from the NAPI layout signals.
 * This auto-detects port metadata so users don't need to hand-write ModuleDefinition.
 *
 * Hierarchical signal names (e.g. "bus.data", "bus.valid" from an interface port)
 * are grouped into a nested PortInfo with an \`interface\` map so that createDut can
 * expose them as \`dut.bus.data\` and \`dut.bus.valid\`.
 */
export declare function buildPortsFromLayout(signals: Record<string, SignalLayout & {
    typeKind: string;
    arrayDims?: number[];
}>, _events: Record<string, number>): Record<string, PortInfo>;
export interface HierarchyNode {
    moduleName: string;
    /** Index of this instance under its name (instance array element index). */
    index?: number;
    /** Whether the name takes an index, even for a single instance. */
    indexed?: boolean;
    signals: Record<string, SignalLayout & {
        typeKind: string;
        arrayDims?: number[];
    }>;
    forDut: Record<string, SignalLayout>;
    ports: Record<string, PortInfo>;
    children: Record<string, HierarchyNode[]>;
}
/**
 * Parse the hierarchy JSON from NAPI into a HierarchyNode tree.
 * Converts snake_case keys to camelCase and auto-detects ports.
 */
export declare function parseHierarchyLayout(json: string, events: Record<string, number>): HierarchyNode;
/**
 * Filter a hierarchy tree based on the dead store elimination policy.
 *
 * - \`"off"\` / undefined → full hierarchy (no filtering)
 * - \`"preserveTopPorts"\` → strip children (only top-module ports survive DSE)
 * - \`"preserveAllPorts"\` → hierarchy intact (all instance ports survive DSE)
 */
export declare function filterHierarchyForDse(hierarchy: HierarchyNode, policy?: "off" | "preserveTopPorts" | "preserveAllPorts"): HierarchyNode;
/**
 * Wrap a raw NAPI simulator handle with direct (zero-copy) operations.
 * The buffer is shared between JS and Rust — no copies per tick.
 */
export declare function wrapDirectSimulatorHandle(raw: NativeFrontendSimulatorHandle): NativeSimulatorHandle;
/**
 * Wrap a raw NAPI simulation handle with direct (zero-copy) operations.
 */
export declare function wrapDirectSimulationHandle(raw: RawNapiSimulationHandle): NativeSimulationHandle;
/**
 * Create a \`NativeCreateFn\` from a raw NAPI addon, suitable for
 * \`Simulator.create(module, { __nativeCreate: ... })\`.
 */
export declare function createSimulatorBridge(addon: RawNapiAddon): NativeCreateFn;
/**
 * Create a \`NativeCreateSimulationFn\` from a raw NAPI addon, suitable for
 * \`Simulation.create(module, { __nativeCreate: ... })\`.
 */
export declare function createSimulationBridge(addon: RawNapiAddon): NativeCreateSimulationFn;
/**
 * Clear the process-global JIT compilation cache.
 *
 * Call this when source files have changed and cached compiled code
 * may be stale (e.g. during HMR or between benchmark iterations).
 */
export declare function clearJitCache(addon: RawNapiAddon): void;
/** Merge multiple {@link CoverageDatabase} objects into one using the native addon. */
export declare function mergeCoverageDatabases(dbs: ReadonlyArray<CoverageDatabase>, addon?: RawNapiAddon): CoverageDatabase;
/** Convert a {@link CoverageDatabase} into a {@link CoverageReport} using the native addon. */
export declare function coverageDatabaseToReport(db: CoverageDatabase, addon?: RawNapiAddon): CoverageReport;
/** Compare two {@link CoverageDatabase} objects (\`base\` -> \`head\`) using the native addon. */
export declare function diffCoverageDatabases(base: CoverageDatabase, head: CoverageDatabase, addon?: RawNapiAddon): CoverageDbDiff;
//# sourceMappingURL=napi-helpers.d.ts.map`,"../../celox/dist/simulation.d.ts":`/**
 * Time-based Simulation.
 *
 * Wraps a NativeSimulationHandle and provides a high-level TypeScript API
 * for clock-driven simulation with automatic scheduling.
 */
import { SimulationCheckpoint } from "./checkpoint.js";
import type { CoverageDatabase, CoverageReport, CreateResult, FourStateValue, ModuleDefinition, NativeSimulationHandle, RuntimeEvent, Severity, SimulatorOptions, SourceFile } from "./types.js";
/**
 * Placeholder for the NAPI binding's \`createSimulation()\`.
 * Stream B will provide the real implementation.
 * @internal
 */
export type NativeCreateSimulationFn = (sources: ReadonlyArray<SourceFile>, moduleName: string, options: SimulatorOptions) => CreateResult<NativeSimulationHandle>;
/**
 * Register the NAPI binding at module load time.
 * @internal
 */
export declare function setNativeSimulationCreate(fn: NativeCreateSimulationFn): void;
export declare class Simulation<P = Record<string, unknown>> {
    private readonly _handle;
    private readonly _dut;
    private readonly _events;
    private readonly _state;
    private readonly _buffer;
    private readonly _layout;
    private readonly _clocks;
    private readonly _defaultMaxSteps;
    private readonly _warnings;
    private _disposed;
    private constructor();
    /**
     * Create a Simulation for the given module.
     *
     * \`\`\`ts
     * import { Top } from "./generated/Top.js";
     * const sim = Simulation.create(Top);
     * sim.addClock("clk", { period: 10 });
     * \`\`\`
     */
    static create<P>(module: ModuleDefinition<P>, options?: SimulatorOptions & {
        __nativeCreate?: NativeCreateSimulationFn;
    }): Simulation<P>;
    /**
     * Create a Simulation directly from Veryl source code.
     *
     * Automatically discovers ports from the NAPI layout — no
     * \`ModuleDefinition\` needed.
     *
     * \`\`\`ts
     * const sim = Simulation.fromSource<CounterPorts>(COUNTER_SOURCE, "Counter");
     * sim.addClock("clk", { period: 10 });
     * sim.runUntil(100);
     * \`\`\`
     */
    static fromSource<P = Record<string, unknown>>(source: string, top: string, options?: SimulatorOptions & {
        nativeAddonPath?: string;
    }): Simulation<P>;
    /** Create a timed Simulation from an external frontend artifact. */
    static fromFrontendArtifact<P = Record<string, unknown>>(artifactJson: string, options?: SimulatorOptions & {
        nativeAddonPath?: string;
    }): Simulation<P>;
    /**
     * Create a Simulation from a Veryl project directory.
     *
     * Searches upward from \`projectPath\` for \`Veryl.toml\`, gathers all
     * \`.veryl\` source files, and builds the simulation using the project's
     * clock/reset settings.
     *
     * \`\`\`ts
     * const sim = Simulation.fromProject<MyPorts>("./my-project", "Top");
     * sim.addClock("clk", { period: 10 });
     * \`\`\`
     */
    static fromProject<P = Record<string, unknown>>(projectPath: string, top: string, options?: SimulatorOptions & {
        nativeAddonPath?: string;
    }): Simulation<P>;
    /** The DUT accessor object — read/write ports as plain properties. */
    get dut(): P;
    /** Analyzer warnings emitted during compilation. */
    get warnings(): readonly string[];
    /**
     * Register a periodic clock.
     *
     * @param name    Clock event name (must match a \`clock\` port).
     * @param opts    Full \`period\` in time units; 0/1 use the minimum period 2.
     *               Optional \`initialDelay\` locates the first rising edge.
     */
    addClock(name: string, opts: {
        period: number;
        initialDelay?: number;
    }): void;
    /**
     * Schedule a one-shot value change for a signal.
     *
     * @param name  Event/signal name.
     * @param opts  \`time\` — absolute time to apply; \`value\` — value to set.
     */
    schedule(name: string, opts: {
        time: number;
        value: number;
    }): void;
    /**
     * Run the simulation until the given time.
     * Processes all scheduled events up to and including \`endTime\`.
     *
     * When \`maxSteps\` is provided, the Rust run loop takes at most that many
     * steps and a \`SimulationTimeoutError\` is thrown if the budget is
     * exhausted before reaching \`endTime\`. A design that executes \`$stop\`
     * returns normally; use \`isStopped()\` to detect the suspension.
     */
    runUntil(endTime: number, opts?: {
        maxSteps?: number;
    }): void;
    /**
     * Advance to the next scheduled event.
     *
     * @returns The time of the processed event, or \`null\` if no events remain.
     */
    step(): number | null;
    /**
     * Take the runtime events the design emitted since the last call, in
     * emission order: \`$display\` and \`$write\` output, reports of severity
     * tasks, \`$finish\` and \`$stop\`.
     */
    drainRuntimeEvents(): RuntimeEvent[];
    /**
     * The covergroup coverage of the simulation (IEEE 1800-2023 clause 19)
     * as of the last completed step: every covergroup type that has an
     * instance, with its coverpoints, crosses, bins and hits, for the type
     * and for each instance. Each call builds the report; reading it changes
     * nothing and advances no time. A design without covergroups, any Veryl
     * design included, reports coverage 100 and no covergroup.
     *
     * Counts are JavaScript numbers, exact up to \`Number.MAX_SAFE_INTEGER\`.
     */
    coverage(): CoverageReport;
    /**
     * Export the portable, mergeable covergroup coverage database
     * (\`celox::CoverageDatabase\`, IEEE 1800-2023 19.9).
     */
    coverageDatabase(): CoverageDatabase;
    /** Save the coverage database to \`path\` as pretty-printed JSON. */
    saveCoverageDb(path: string): void;
    /**
     * Load a coverage database from \`path\` and merge its type-level coverage
     * into this simulation (IEEE 1800-2023 19.9).
     */
    loadCoverageDb(path: string): void;
    /**
     * Merge an in-memory coverage database into this simulation's type-level
     * coverage (IEEE 1800-2023 19.9).
     */
    loadCoverageDatabase(db: CoverageDatabase): void;
    /**
     * Configure the coverage database path saved automatically when the
     * simulation finishes, as \`$set_coverage_db_name\` does (IEEE 1800-2023 19.9).
     */
    setCoverageDbName(path: string): void;
    /**
     * Make \`runUntil()\`, \`step()\` and the waits throw after the time step of
     * the first report of at least \`severity\`, such as \`"error"\` for
     * \`$error\` and failed assertions. While it is set, each report keeps the
     * exact time it was issued at. \`null\` throws only at \`$fatal\`.
     */
    setFailOn(severity: Severity | null): void;
    /** Current simulation time. */
    time(): number;
    /**
     * Peek at the time of the next scheduled event without advancing.
     *
     * @returns The time of the next event, or \`null\` if no events are scheduled.
     */
    nextEventTime(): number | null;
    /**
     * Whether a process of the design requested the end of the simulation.
     * Once it has, \`step()\` and \`nextEventTime()\` return \`null\`.
     */
    isFinished(): boolean;
    /**
     * Whether the last \`step()\` or \`runUntil()\` returned early because a
     * process of the design executed \`$stop\`. The next call continues the
     * simulation after the \`$stop\`.
     */
    isStopped(): boolean;
    /**
     * Step until \`condition()\` returns true.
     *
     * @returns The simulation time when the condition became true.
     * @throws SimulationTimeoutError if \`maxSteps\` is exceeded.
     */
    waitUntil(condition: () => boolean, opts?: {
        maxSteps?: number;
    }): number;
    /**
     * Wait for \`count\` rising edges of the given clock.
     *
     * Detects actual posedges by reading the clock signal directly from the
     * shared buffer (clock ports are excluded from the DUT proxy). In a
     * four-state simulation, a change from x or z to 1 and from 0 to x or z
     * is a posedge too (IEEE 1800-2023 Table 9-2).
     * The clock must have been registered via \`addClock\`.
     *
     * @returns The simulation time after the edges are observed.
     * @throws SimulationTimeoutError if \`maxSteps\` is exceeded.
     */
    waitForCycles(clock: string, count: number, opts?: {
        maxSteps?: number;
    }): number;
    /**
     * Assert and release a reset signal.
     *
     * The active level is determined automatically from the Veryl type:
     * - \`reset\` / \`reset_async_high\` / \`reset_sync_high\` → active-high (1)
     * - \`reset_async_low\` / \`reset_sync_low\` → active-low (0)
     *
     * For sync resets (with an associated clock from FfDeclaration), advances
     * \`activeCycles\` worth of the associated clock's period using \`runUntil\`.
     * For async resets without an associated clock, \`duration\` must be specified.
     * An explicit \`duration\` overrides cycle-based calculation for either type.
     */
    reset(signal: string, opts?: {
        activeCycles?: number;
        duration?: number;
    }): void;
    /**
     * Read the raw 4-state (value + mask) pair for the named port.
     *
     * Like an output read through \`dut\`, this evaluates combinational logic
     * first when inputs changed since the last evaluation.
     */
    fourState(portName: string): FourStateValue;
    /** Write current signal values to VCD at the given timestamp. */
    dump(timestamp: number): void;
    /**
     * Save the design state, simulation time, clocks and pending events.
     *
     * The checkpoint can be restored any number of times, into this simulation
     * or into another one created from the same design.
     */
    checkpoint(): SimulationCheckpoint;
    /**
     * Return to the state saved in \`checkpoint\`, including its simulation time.
     *
     * Throws if the checkpoint comes from another design, or if VCD output has
     * already passed the checkpoint's time; call \`switchVcd()\` first then.
     */
    restore(checkpoint: SimulationCheckpoint): void;
    /**
     * Finish the current VCD file and continue the waveform in a new file at
     * \`path\`, whose timestamps start over. Call it before \`restore()\` or
     * \`loadState()\` returns to a time the current file has already passed.
     */
    switchVcd(path: string): void;
    /**
     * Save the value of every state object, by signal path, together with the
     * simulation time, clocks and pending events, as state file bytes.
     */
    saveState(): Uint8Array;
    /**
     * Load state file bytes saved by \`Simulation.saveState()\`, including the
     * simulation time, clocks and pending events.
     *
     * Throws without changing anything if the file does not match this design
     * or was saved from a \`Simulator\`, or if VCD output has already passed the
     * saved time; call \`switchVcd()\` first then.
     */
    loadState(bytes: Uint8Array): void;
    /** Release native resources. */
    dispose(): void;
    /**
     * Report the DUT's input writes to the timed scheduler, which settles the
     * current time first when a process may see them or a clock changed.
     */
    private noteHostWrites;
    /** Rebuild the clock registry from the clocks the handle now runs. */
    private syncClocks;
    private resolveEvent;
    private ensureAlive;
}
//# sourceMappingURL=simulation.d.ts.map`,"../../celox/dist/simulator.d.ts":`/**
 * Event-based Simulator.
 *
 * Wraps a NativeSimulatorHandle and provides a high-level TypeScript API
 * for manually controlling clock edges via \`tick()\`.
 */
import { SimulatorCheckpoint } from "./checkpoint.js";
import type { ClockEdge, CoverageDatabase, CoverageReport, CreateResult, EventHandle, FourStateValue, FrontendSimulatorHandle, ModuleDefinition, NativeSimulatorHandle, SimulatorOptions, SourceFile } from "./types.js";
/**
 * Placeholder for the NAPI binding's \`createSimulator()\`.
 * Stream B will provide the real implementation; until then tests can
 * inject a mock via \`Simulator.create()\` options or by replacing this
 * module.
 * @internal
 */
export type NativeCreateFn = (sources: ReadonlyArray<SourceFile>, moduleName: string, options: SimulatorOptions) => CreateResult<NativeSimulatorHandle>;
/**
 * Register the NAPI binding at module load time.
 * Called once by the package entry point after loading the native addon.
 * @internal
 */
export declare function setNativeSimulatorCreate(fn: NativeCreateFn): void;
export declare class Simulator<P = Record<string, unknown>> {
    private readonly _handle;
    private readonly _dut;
    private readonly _events;
    private readonly _eventIds;
    private readonly _defaultEventId;
    private readonly _state;
    private readonly _buffer;
    private readonly _layout;
    private readonly _warnings;
    private _disposed;
    private constructor();
    /**
     * Create a Simulator for the given module.
     *
     * \`\`\`ts
     * import { Adder } from "./generated/Adder.js";
     * const sim = Simulator.create(Adder);
     * \`\`\`
     */
    static create<P>(module: ModuleDefinition<P>, options?: SimulatorOptions & {
        /** Override for testing — inject a mock NAPI create function. */
        __nativeCreate?: NativeCreateFn;
    }): Simulator<P>;
    /**
     * Create a Simulator directly from Veryl source code.
     *
     * Automatically discovers ports from the NAPI layout — no
     * \`ModuleDefinition\` needed.
     *
     * \`\`\`ts
     * const sim = Simulator.fromSource<AdderPorts>(ADDER_SOURCE, "Adder");
     * sim.dut.a = 100;
     * sim.dut.b = 200;
     * sim.tick();
     * expect(sim.dut.sum).toBe(300);
     * \`\`\`
     */
    static fromSource<P = Record<string, unknown>>(source: string, top: string, options?: SimulatorOptions & {
        nativeAddonPath?: string;
    }): Simulator<P>;
    /**
     * Create a Simulator from a versioned artifact emitted by an external
     * frontend built with \`celox-frontend-sdk\`.
     */
    static fromFrontendArtifact<P = Record<string, unknown>>(artifactJson: string, options?: SimulatorOptions & {
        nativeAddonPath?: string;
    }): Simulator<P>;
    /**
     * Wrap a raw simulator handle returned by a frontend-owned native or WASM
     * addon.
     *
     * This is the adapter boundary for frontend packages. A frontend's public
     * API can accept its own artifact type, call its native \`fromMyArtifact\`
     * function, then pass the returned handle here. No Celox artifact JSON is
     * involved.
     */
    static fromFrontendHandle<P = Record<string, unknown>>(raw: FrontendSimulatorHandle, options?: Pick<SimulatorOptions, "deadStorePolicy">): Simulator<P>;
    /**
     * Create a Simulator from a Veryl project directory.
     *
     * Searches upward from \`projectPath\` for \`Veryl.toml\`, gathers all
     * \`.veryl\` source files, and builds the simulator using the project's
     * clock/reset settings.
     *
     * \`\`\`ts
     * const sim = Simulator.fromProject<MyPorts>("./my-project", "Top");
     * \`\`\`
     */
    static fromProject<P = Record<string, unknown>>(projectPath: string, top: string, options?: SimulatorOptions & {
        nativeAddonPath?: string;
    }): Simulator<P>;
    /** The DUT accessor object — read/write ports as plain properties. */
    get dut(): P;
    /** Analyzer warnings emitted during compilation. */
    get warnings(): readonly string[];
    /**
     * Run clock periods of an event's signal.
     *
     * One tick is the event's active edge, then its inactive edge: every
     * domain sensitive to either runs, including domains of the opposite edge
     * and clocks derived from the signal, and the signal ends at its inactive
     * level. See the execution semantics guide for the SystemVerilog this is
     * equivalent to.
     *
     * A single numeric argument is the tick count for the default event. When a
     * second argument is not \`undefined\`, a numeric first argument is treated as
     * a raw event ID. Therefore, use \`tick(id, 1)\` to tick a raw event ID once.
     * Prefer an \`EventHandle\` returned by \`this.event()\` when selecting an event.
     * \`tick(undefined, count)\` ticks the default event.
     *
     * @param event  Optional event handle or known raw event ID. If omitted,
     *               ticks the first (default) event.
     * @param count  Number of ticks as an unsigned 32-bit integer. Zero evaluates
     *               pending combinational logic without triggering an event.
     *               Default: 1.
     * @throws RangeError if the count or selected event ID is invalid, or if the
     *         selected event ID is not known to this Simulator.
     * @throws Error if a positive count uses the default event but the Simulator
     *         has no events.
     */
    tick(event?: EventHandle | number, count?: number): void;
    tick(count?: number): void;
    /**
     * Move a clock's signal to 1 and run every domain sensitive to that
     * rising edge: its own domain when the edge is its active edge, clocks
     * computed combinationally from it (sampling the state before the edge),
     * and the domains the commit clocks in turn. The signal stays high; an
     * edge to the level the signal already has does nothing.
     *
     * @param event  Event handle or known raw event ID. Defaults to the first
     *               event.
     */
    posedge(event?: EventHandle | number): void;
    /** Move a clock's signal to 0; see \`posedge()\`. */
    negedge(event?: EventHandle | number): void;
    /**
     * The event's active edge: rising for a positive-edge clock or an
     * active-high reset (including Veryl's \`clock\` under a \`posedge\` clock
     * type), falling otherwise. See \`posedge()\`.
     */
    activeEdge(event?: EventHandle | number): void;
    /** The edge opposite to the event's active edge. See \`posedge()\`. */
    inactiveEdge(event?: EventHandle | number): void;
    /**
     * Move several event signals at one instant. Every domain sensitive to
     * one of the edges evaluates against the state before them, then all of
     * them commit, as coincident edges in hardware.
     */
    edges(moves: ReadonlyArray<readonly [EventHandle | number, ClockEdge]>): void;
    private resolveEventId;
    private activeIsRising;
    /** Resolve an event name to a handle for use with \`tick()\`. */
    event(name: string): EventHandle;
    /**
     * Read the raw 4-state (value + mask) pair for the named port.
     *
     * Like an output read through \`dut\`, this evaluates combinational logic
     * first when inputs changed since the last evaluation.
     */
    fourState(portName: string): FourStateValue;
    /** Write current signal values to VCD at the given timestamp. */
    dump(timestamp: number): void;
    /**
     * Save the design state.
     *
     * The checkpoint can be restored any number of times, into this simulator
     * or into another one created from the same design.
     */
    checkpoint(): SimulatorCheckpoint;
    /**
     * Return to the state saved in \`checkpoint\`.
     *
     * Throws if the checkpoint comes from another design. VCD output records
     * the restored values as changes at the next \`dump()\`.
     */
    restore(checkpoint: SimulatorCheckpoint): void;
    /**
     * Finish the current VCD file and continue the waveform in a new file at
     * \`path\`, whose timestamps start over. Use it to record a simulator rewound
     * by \`restore()\` or \`loadState()\`: \`dump()\` rejects a timestamp earlier
     * than the last one it wrote.
     */
    switchVcd(path: string): void;
    /**
     * Save the value of every state object, by signal path, as state file
     * bytes. Unlike a checkpoint, a state file loads into simulators built
     * with another backend or optimization level, and can be written to disk.
     */
    saveState(): Uint8Array;
    /**
     * Load state file bytes saved by \`saveState()\`, matching signals by path.
     *
     * Throws without changing anything if a register, memory or input of this
     * design is missing from the file or has another width.
     */
    loadState(bytes: Uint8Array): void;
    /**
     * Return the covergroup coverage of the simulator (IEEE 1800-2023 clause 19).
     */
    coverage(): CoverageReport;
    /**
     * Export the portable, mergeable covergroup coverage database
     * (\`celox::CoverageDatabase\`, IEEE 1800-2023 19.9).
     */
    coverageDatabase(): CoverageDatabase;
    /** Save the coverage database to \`path\` as pretty-printed JSON. */
    saveCoverageDb(path: string): void;
    /**
     * Load a coverage database from \`path\` and merge its type-level coverage
     * into this simulator (IEEE 1800-2023 19.9).
     */
    loadCoverageDb(path: string): void;
    /**
     * Merge an in-memory coverage database into this simulator's type-level
     * coverage (IEEE 1800-2023 19.9).
     */
    loadCoverageDatabase(db: CoverageDatabase): void;
    /** Release native resources. */
    dispose(): void;
    private ensureAlive;
    private assertKnownEventId;
}
//# sourceMappingURL=simulator.d.ts.map`,"../../celox/dist/testbench.d.ts":`import { type NapiInjectedComponent, type NapiTestResult } from "./napi-helpers.js";
import type { SimulatorOptions, SourceFile } from "./types.js";
export type TbPort = {
    direction: "input" | "output";
    role?: "clock" | "reset";
};
export type TbParameter = {
    type: "value" | "string";
    optional?: boolean;
};
export type TbFourStateValue = {
    value: bigint;
    maskXz: bigint;
};
export type TbOutputValue = bigint | TbFourStateValue;
export interface TbComponentContext<State> {
    readonly instance: string;
    readonly state: State;
    readonly inputs: Readonly<Record<string, bigint>>;
    readonly masks: Readonly<Record<string, bigint>>;
    readonly params: Readonly<Record<string, bigint | string | undefined>>;
    readonly cycle: bigint;
    readonly time: bigint;
    readonly seed: bigint;
    readonly firedClock?: string;
    readonly fourState: boolean;
}
export interface TbComponentEffects {
    outputs?: Record<string, TbOutputValue>;
    failures?: string[];
    logs?: string[];
    finish?: boolean;
}
export type TbMethodArgument = {
    name: string;
    type: "value" | "string";
};
export interface TbMethodResult extends TbComponentEffects {
    returnValue?: bigint;
}
export interface TbMethodDefinition<State> {
    args?: TbMethodArgument[];
    /** Omit for a unit-returning method. */
    returns?: {
        width: number;
    };
    call(context: TbComponentContext<State>, args: ReadonlyArray<bigint | string | undefined>): TbMethodResult | undefined;
}
export interface TbComponentDefinition<State> {
    kind: "clocked" | "method_only";
    ports?: Record<string, TbPort>;
    params?: Record<string, TbParameter>;
    methods?: Record<string, TbMethodDefinition<State>>;
    create?(context: Omit<TbComponentContext<never>, "state">): State;
    onInit?(context: TbComponentContext<State>): TbComponentEffects | undefined;
    onClock?(context: TbComponentContext<State>): TbComponentEffects | undefined;
    onReset?(context: TbComponentContext<State>): TbComponentEffects | undefined;
    onFinish?(context: TbComponentContext<State>): TbComponentEffects | undefined;
}
/**
 * Define a synchronous TypeScript implementation of a Veryl clocked or
 * method-only testbench component. No Rust/Wasm component library is built;
 * the callback is injected into a single \`runTest\` invocation.
 */
export declare function defineTbComponent<State = undefined>(definition: TbComponentDefinition<State>): InjectedTbComponent;
export interface InjectedTbComponent {
    /** @internal */ readonly manifest: string;
    /** @internal */ readonly handler: NapiInjectedComponent["handler"];
}
export interface RunTestOptions extends SimulatorOptions {
    components?: Record<string, InjectedTbComponent>;
}
/** Compile Veryl sources and run a native testbench with optional TS components. */
export declare function runTest(sources: ReadonlyArray<SourceFile>, top: string, options?: RunTestOptions): NapiTestResult;
/** Run a Veryl native testbench against an external frontend artifact. */
export declare function runTestWithFrontendArtifact(artifactJson: string, sources: ReadonlyArray<SourceFile>, top: string, options?: RunTestOptions): NapiTestResult;
/** Run a Veryl project testbench with optional TS components. */
export declare function runTestFromProject(projectPath: string, top: string, options?: RunTestOptions): NapiTestResult;
//# sourceMappingURL=testbench.d.ts.map`,"../../celox/dist/types.d.ts":`/**
 * @celox-sim/celox — Core type definitions
 *
 * These types define the contract between:
 *   - Stream A (type generator): produces ModuleDefinition
 *   - Stream B (NAPI bindings): produces CreateResult / NativeHandles
 *   - Stream C (this package): consumes both
 */
/** A source file with its path and content. */
export interface SourceFile {
    readonly path: string;
    readonly content: string;
}
/**
 * A compiled module descriptor emitted by \`celox-gen-ts\`.
 * The type parameter \`Ports\` carries the generated port interface
 * (e.g. \`AdderPorts\`) so that \`Simulator.create(Adder)\` returns
 * a correctly-typed DUT accessor.
 */
export interface ModuleDefinition<Ports = Record<string, unknown>> {
    readonly __celox_module: true;
    readonly name: string;
    readonly sources: ReadonlyArray<SourceFile>;
    readonly ports: Record<string, PortInfo>;
    readonly events: string[];
    /** Absolute path to the Veryl project directory (set by Vite plugin). */
    readonly projectPath?: string;
    /** Default options baked in by the Vite plugin (e.g. via \`?dse=\` query). */
    readonly defaultOptions?: SimulatorOptions;
    /** Phantom field — never set at runtime. Carries the \`Ports\` type. */
    readonly __ports?: Ports;
}
/** Metadata for a single port / interface member. */
export interface PortInfo {
    readonly direction: "input" | "output" | "inout" | "internal";
    readonly type: "clock" | "reset" | "logic" | "bit" | "string";
    readonly width: number;
    readonly arrayDims?: readonly number[];
    readonly is4state?: boolean;
    /** Nested interface members (recursive). */
    readonly interface?: Record<string, PortInfo>;
}
/**
 * Byte-level location of a signal inside the SharedArrayBuffer.
 * @internal
 */
export interface SignalLayout {
    /** Byte offset within the STABLE region. */
    readonly offset: number;
    /** Bit width of the signal. */
    readonly width: number;
    /** Number of bytes occupied (ceil(width/8)). */
    readonly byteSize: number;
    /** If true, a mask plane follows the value plane. */
    readonly is4state: boolean;
    readonly direction: "input" | "output" | "inout" | "internal";
    /** Byte stride between unpacked-array elements in native memory. */
    readonly arrayElementStride?: number;
    /** Byte size of one unpacked-array value or mask plane. */
    readonly arrayPlaneSize?: number;
    /** The Veryl type kind (e.g. "clock", "reset_async_high", "logic"). */
    readonly typeKind?: string;
    /** For reset signals, the name of the associated clock (from FfDeclaration). */
    readonly associatedClock?: string;
}
/**
 * Metadata shared by frontend-owned native and WASM simulator handles.
 */
/**
 * Saved design state created by a handle's \`checkpoint()\`. Only a handle of
 * the same kind, built from the same design, can restore it.
 * @internal
 */
export interface NativeCheckpoint {
    /** Size of the saved design state in bytes. */
    readonly stateSize: number;
}
/**
 * Saved state of a time-based simulation handle.
 * @internal
 */
export interface NativeSimulationCheckpoint extends NativeCheckpoint {
    /** Simulation time at which the checkpoint was taken. */
    readonly time: number;
}
export interface StringHeapAccess {
    decodeString?(handle: number): string;
    encodeString?(text: string): number;
}
/** Bind native methods to their owning addon instance. */
export declare function bindStringHeap(raw: StringHeapAccess): StringHeapAccess;
interface FrontendSimulatorHandleMetadata extends StringHeapAccess {
    readonly layoutJson: string;
    readonly eventsJson: string;
    readonly hierarchyJson: string;
    readonly warningsJson: string;
    readonly stableSize: number;
    readonly totalSize: number;
    dispose(): void;
}
/** Raw simulator handle returned by a frontend-owned native addon. */
export interface NativeFrontendSimulatorHandle extends FrontendSimulatorHandleMetadata {
    tick(eventId: number): void;
    tickN(eventId: number, count: number): void;
    /**
     * Move event signals through coincident edges and run every domain
     * sensitive to them: \`rising[i]\` gives the direction of \`eventIds[i]\`.
     * \`dirty\` says whether combinational logic has pending changes (default
     * \`true\`: it settles first). Returns whether combinational logic is
     * settled afterwards. Absent on addons without explicit edges.
     */
    edges?(eventIds: number[], rising: boolean[], dirty?: boolean): boolean;
    /** Whether the event's active edge is rising. */
    activeEdgeIsRising?(eventId: number): boolean;
    evalComb(): void;
    dump(timestamp: number): void;
    sharedMemory(): Uint8Array;
    /** Save the design state. Absent on addons without checkpoint support. */
    checkpoint?(): NativeCheckpoint;
    /** Restore a checkpoint and settle combinational logic. */
    restore?(checkpoint: NativeCheckpoint): void;
    /** Save every state object by path as state file bytes. */
    saveState?(): Uint8Array;
    /** Load state file bytes and settle combinational logic. */
    loadState?(bytes: Uint8Array): void;
    /** Continue the waveform in a new VCD file. */
    switchVcd?(path: string): void;
    /** The covergroup coverage report as JSON (\`celox::CoverageReport\`). */
    coverageJson?(): string;
    /** The coverage database as JSON (\`celox::CoverageDatabase\`). */
    coverageDbJson?(): string;
    /** Save the coverage database to \`path\` as pretty-printed JSON. */
    saveCoverageDb?(path: string): void;
    /** Load a coverage database from \`path\` and merge its type-level coverage. */
    loadCoverageDb?(path: string): void;
    /** Load a coverage database from JSON and merge its type-level coverage. */
    loadCoverageDbJson?(json: string): void;
    initialMemoryBytes?: never;
    combWasmBytes?: never;
    eventWasmBytes?: never;
}
/** Raw simulator handle returned by a frontend-owned WASM addon. */
export interface WasmFrontendSimulatorHandle extends FrontendSimulatorHandleMetadata {
    initialMemoryBytes(): Uint8Array | number[];
    combWasmBytes(): Uint8Array | number[];
    /** Internal floating-point helper for generated simulation modules. */
    evaluateFloat?(lhs: bigint, rhs: bigint, code: bigint): bigint;
    /** Internal heap helper for generated simulation modules, which loads
     * the memory files of \`$readmemh\`. */
    heapCall?(code: bigint, a: bigint, b: bigint, c: bigint): bigint;
    eventWasmBytes(name: string): Uint8Array | number[];
    /**
     * Per event name, the derived domains its ticks and edges run, as JSON.
     * Absent on addons that predate explicit edges.
     */
    edgePlansJson?(): string;
    /** The \`"evalOnly"\` or \`"apply"\` phase module of an event's kernels. */
    eventPhaseWasmBytes?(name: string, phase: "evalOnly" | "apply"): Uint8Array | number[];
    /**
     * Offset where the checkpointable design state starts (it ends at
     * \`stableSize\`). Absent on addons without checkpoint support.
     */
    readonly stateOffset?: number;
    /** Identity of the checkpointable state layout. */
    readonly stateFingerprint?: string;
    tick?: never;
    tickN?: never;
    evalComb?: never;
    dump?: never;
    sharedMemory?: never;
}
/**
 * Raw simulator handle returned by a frontend-owned native or WASM addon.
 * Frontend packages pass this to \`Simulator.fromFrontendHandle\`.
 */
export type FrontendSimulatorHandle = NativeFrontendSimulatorHandle | WasmFrontendSimulatorHandle;
/**
 * Opaque handle returned by NAPI for event-based simulation.
 * @internal
 */
export interface NativeSimulatorHandle extends StringHeapAccess {
    tick(eventId: number): void;
    tickN(eventId: number, count: number): void;
    /**
     * Move event signals through coincident edges and run every domain
     * sensitive to them: \`rising[i]\` gives the direction of \`eventIds[i]\`.
     * \`dirty\` says whether combinational logic has pending changes (default
     * \`true\`: it settles first). Returns whether combinational logic is
     * settled afterwards. Absent on addons without explicit edges.
     */
    edges?(eventIds: number[], rising: boolean[], dirty?: boolean): boolean;
    /** Whether the event's active edge is rising. */
    activeEdgeIsRising?(eventId: number): boolean;
    evalComb(): void;
    dump(timestamp: number): void;
    dispose(): void;
    /**
     * Whether the tiered backend has adopted its compiled tier.
     * Present only on handles created through \`newTiered()\`; reads live so
     * repeated calls track promotion progress.
     */
    tierCompiled?(): boolean | null;
    /** Save the design state. Absent when the handle cannot checkpoint. */
    checkpoint?(): NativeCheckpoint;
    /** Restore a checkpoint and settle combinational logic. */
    restore?(checkpoint: NativeCheckpoint): void;
    /** Save every state object by path as state file bytes. */
    saveState?(): Uint8Array;
    /** Load state file bytes and settle combinational logic. */
    loadState?(bytes: Uint8Array): void;
    /** Continue the waveform in a new VCD file. */
    switchVcd?(path: string): void;
    /** The covergroup coverage of the simulator. */
    coverage?(): CoverageReport;
    /** Export the portable, mergeable coverage database. */
    coverageDatabase?(): CoverageDatabase;
    /** Save the coverage database to \`path\`. */
    saveCoverageDb?(path: string): void;
    /** Load and merge a coverage database from \`path\`. */
    loadCoverageDb?(path: string): void;
    /** Load and merge an in-memory coverage database. */
    loadCoverageDatabase?(db: CoverageDatabase): void;
}
/**
 * Opaque handle returned by NAPI for time-based simulation.
 * @internal
 */
/** The severity of a report (IEEE 1800-2023 20.10). */
export type Severity = "info" | "warning" | "error" | "fatal";
/** The assertion whose action block issued a report. */
export interface AssertionSite {
    /** The statement label, which names the assertion within its scope. */
    label?: string;
    directive: "assert" | "assume" | "cover";
    /** \`"observed"\` is \`#0\`. */
    deferral: "none" | "observed" | "final";
    /** Which action block issued the report. */
    outcome: "pass" | "fail";
}
/**
 * What a severity task (\`$info\`, \`$warning\`, \`$error\`, \`$fatal\`) reports.
 * \`message\` holds the formatted bytes; decode them explicitly when the
 * design emits text.
 */
export interface Report {
    kind: "report";
    severity: Severity;
    message: Uint8Array;
    /** The simulation time, when it is known (see \`Simulation.setFailOn\`). */
    time?: number;
    /** The hierarchical name of the scope that issued the report. */
    scope?: string;
    /** The file and line of the task call. */
    file?: string;
    line?: number;
    assertion?: AssertionSite;
}
/** A runtime event a simulation drains with \`drainRuntimeEvents()\`. */
export type RuntimeEvent = {
    kind: "display" | "write";
    message: Uint8Array;
} | Report | {
    kind: "finish" | "stop";
}
/** Events the design's event buffer overwrote before they were drained. */
 | {
    kind: "missed";
    count: number;
};
/**
 * The covergroup coverage of a simulation (IEEE 1800-2023 clause 19), as
 * \`Simulation.coverage()\` returns it: an object parsed from the JSON of the
 * Rust \`celox::CoverageReport\`. Every field is always present.
 *
 * Coverage values are percentages. Hit counts, sample counts and bin
 * counts are 64-bit unsigned integers in the simulator and JavaScript
 * numbers here: exact up to \`Number.MAX_SAFE_INTEGER\` (2^53 - 1), rounded
 * above it.
 */
export interface CoverageReport {
    /** What \`$get_coverage()\` gives now: 100 without an instance. */
    coverage: number;
    /** The covergroup types that have an instance, by name. */
    covergroups: CovergroupReport[];
}
/** A covergroup type, with the bins of all its instances. */
export interface CovergroupReport {
    /** The hierarchical name of the type, such as \`"Top.cg"\`. */
    name: string;
    /** \`type_option.comment\`; \`weight\` and \`goal\` are \`type_option\` too. */
    comment: string;
    weight: number;
    goal: number;
    mergeInstances: boolean;
    /** What \`get_coverage()\` gives, in percent. */
    coverage: number;
    /** The covered bins and the bins, as \`get_coverage(covered, total)\`. */
    covered: number;
    total: number;
    /**
     * The coverpoints and crosses with the bins of all instances, where the
     * bins of one name are one bin whose hits add up (19.11.3).
     */
    items: CoverItemReport[];
    /** The instances in the order they were created. */
    instances: CovergroupInstanceReport[];
}
/** An instance of a covergroup. */
export interface CovergroupInstanceReport {
    /** \`option.name\`, such as \`"Top.cg#0"\` when the design sets none. */
    name: string;
    comment: string;
    weight: number;
    goal: number;
    atLeast: number;
    perInstance: boolean;
    /** Whether \`stop()\` was not the last of its \`start()\` and \`stop()\`. */
    collecting: boolean;
    /** Whether the object of the instance is still reachable. */
    live: boolean;
    /** The samples taken while the instance was collecting. */
    samples: number;
    /** What \`get_inst_coverage()\` gives, in percent. */
    coverage: number;
    covered: number;
    total: number;
    /** The coverpoints in declaration order, then the crosses. */
    items: CoverItemReport[];
}
/** A coverpoint or a cross. */
export interface CoverItemReport {
    name: string;
    kind: "coverpoint" | "cross";
    /** The coverpoints a cross crosses; empty for a coverpoint. */
    coverpoints: string[];
    comment: string;
    weight: number;
    goal: number;
    atLeast: number;
    coverage: number;
    covered: number;
    total: number;
    /**
     * The bins that have a value. A \`default\` bin array (\`bins d[] = default;\`)
     * has a bin of kind \`"default"\` for each value that was sampled, named
     * by the value, such as \`"d[11]"\`. Of a cross, its declared bins, then
     * the automatic bins that were sampled and as many unsampled ones as
     * \`option.cross_num_print_missing\` asks for.
     */
    bins: BinReport[];
    /**
     * For a cross, the number of unlisted automatic bins. For a coverpoint,
     * the hits an older checkpoint stored without their default-bin values.
     */
    omittedBins: number;
}
/** A bin with its hits. */
export interface BinReport {
    /** The name as 19.11.3 gives it, such as \`"lo"\`, \`"auto[3]"\` or \`"<lo,auto[1]>"\`. */
    name: string;
    /**
     * \`"bins"\` counts towards coverage; \`"default"\` is a \`default\` or
     * \`default sequence\` bin, \`"ignore"\` an \`ignore_bins\` and \`"illegal"\` an
     * \`illegal_bins\` bin.
     */
    kind: "bins" | "default" | "ignore" | "illegal";
    hits: number;
    /** Whether the bin has the \`atLeast\` hits its item needs. */
    covered: boolean;
}
/** Metadata for one simulation run recorded in a {@link CoverageDatabase}. */
export interface CoverageDbRun {
    name?: string;
    toolVersion?: string;
}
/** Portable, mergeable covergroup coverage database (IEEE 1800-2023 19.9). */
export interface CoverageDatabase {
    formatVersion: number;
    runs?: CoverageDbRun[];
    covergroups: CoverageDbGroup[];
}
/** One covergroup type stored in a {@link CoverageDatabase}. */
export interface CoverageDbGroup {
    name: string;
    /** Lossless 64-bit type key encoded as a decimal string (\`"0"\` matches by name). */
    key?: string | number;
    comment?: string;
    weight?: number;
    goal?: number;
    mergeInstances?: boolean;
    /** Whether type-level scoring uses merged \`items\` (e.g. after \`$load_coverage_db\`). */
    mergedTypeScoring?: boolean;
    samples?: number;
    items: CoverageDbItem[];
    instances?: CoverageDbInstance[];
}
/** Per-instance coverage stored in a {@link CoverageDbGroup}. */
export interface CoverageDbInstance {
    name: string;
    comment?: string;
    weight?: number;
    goal?: number;
    atLeast?: number;
    perInstance?: boolean;
    getInstCoverage?: boolean;
    samples?: number;
    items: CoverageDbItem[];
}
/** One crossed coverpoint axis in a {@link CoverageDbCrossShape}. */
export interface CoverageDbCrossDim {
    bins: string[];
    classes?: number[];
    classCount?: number;
}
/** Portable cross shape used to compute exact unions of automatic cross bins across runs. */
export interface CoverageDbCrossShape {
    dims: CoverageDbCrossDim[];
    automaticRuns?: [number, number][];
}
/** One coverpoint or cross stored in a {@link CoverageDatabase}. */
export interface CoverageDbItem {
    name: string;
    kind: "coverpoint" | "cross";
    id?: number;
    coverpoints?: string[];
    comment?: string;
    weight?: number;
    goal?: number;
    atLeast?: number;
    bins: CoverageDbBin[];
    autoBins?: CoverageDbBin[];
    autoBinTotal?: number;
    autoShapes?: CoverageDbCrossShape[];
}
/** One bin and its cumulative hit count in a {@link CoverageDatabase}. */
export interface CoverageDbBin {
    name: string;
    kind: "bins" | "default" | "ignore" | "illegal";
    hits: number;
}
/** Structural diff between two coverage databases. */
export interface CoverageDbDiff {
    baseCoverage: number;
    headCoverage: number;
    delta: number;
    covergroups: CoverageDbGroupDiff[];
}
/** Diff of a single covergroup between two coverage databases. */
export interface CoverageDbGroupDiff {
    name: string;
    baseCoverage: number | null;
    headCoverage: number | null;
    delta: number;
    items: CoverageDbItemDiff[];
}
/** Diff of a single coverpoint or cross between two coverage databases. */
export interface CoverageDbItemDiff {
    name: string;
    kind: "coverpoint" | "cross";
    baseCoverage: number | null;
    headCoverage: number | null;
    delta: number;
    newlyCovered: string[];
    newlyUncovered: string[];
}
export interface NativeSimulationHandle extends StringHeapAccess {
    addClock(eventId: number, period: number, initialDelay: number): void;
    schedule(eventId: number, time: number, value: number): void;
    runUntil(endTime: number): void;
    /**
     * Advance until \`endTime\` taking at most \`maxSteps\` steps; \`false\` when
     * the steps ran out first, at the time of the last step.
     */
    runUntilBounded?(endTime: number, maxSteps: number): boolean;
    /**
     * Report that the host wrote the shared memory: the next step settles the
     * current time when a process may see the writes or an event signal
     * changed.
     */
    noteHostWrites?(): void;
    step(): number | null;
    time(): number;
    nextEventTime(): number | null;
    /** Whether a process requested the end of the simulation. */
    isFinished?(): boolean;
    /** Whether the last step or run returned early at \`$stop\`. */
    isStopped?(): boolean;
    evalComb(): void;
    dump(timestamp: number): void;
    dispose(): void;
    /** Save the design state, time, clocks and pending events. */
    checkpoint?(): NativeSimulationCheckpoint;
    /** Restore a checkpoint and settle combinational logic. */
    restore?(checkpoint: NativeSimulationCheckpoint): void;
    /** Save the state, time, clocks and pending events as state file bytes. */
    saveState?(): Uint8Array;
    /** Load state file bytes and settle combinational logic. */
    loadState?(bytes: Uint8Array): void;
    /** Registered periodic clocks, by event ID. */
    clockPeriods?(): {
        eventId: number;
        period: number;
    }[];
    /** Continue the waveform in a new VCD file. */
    switchVcd?(path: string): void;
    /** Take the runtime events emitted since the last call. */
    drainRuntimeEvents?(): RuntimeEvent[];
    /** Fail runs and steps at a report of at least \`severity\`. */
    setFailOn?(severity: Severity | null): void;
    /** The covergroup coverage as of the last completed step. */
    coverage?(): CoverageReport;
    /** Export the portable, mergeable coverage database. */
    coverageDatabase?(): CoverageDatabase;
    /** Save the coverage database to \`path\`. */
    saveCoverageDb?(path: string): void;
    /** Load and merge a coverage database from \`path\`. */
    loadCoverageDb?(path: string): void;
    /** Load and merge an in-memory coverage database. */
    loadCoverageDatabase?(db: CoverageDatabase): void;
    /** Set the path saved automatically on simulation finish. */
    setCoverageDbName?(path: string): void;
}
/**
 * Union of both handle types for code that is handle-agnostic.
 * @internal
 */
export type NativeHandle = NativeSimulatorHandle | NativeSimulationHandle;
/**
 * Result returned by NAPI \`create()\`.
 * @internal
 */
export interface CreateResult<H extends NativeHandle = NativeHandle> {
    /** The simulator's internal memory buffer shared zero-copy. */
    readonly buffer: ArrayBuffer | SharedArrayBuffer;
    /** Per-signal byte layout within \`buffer\`. */
    readonly layout: Record<string, SignalLayout>;
    /** Event name → internal event ID mapping. */
    readonly events: Record<string, number>;
    /** Native control handle. */
    readonly handle: H;
    /** Full instance hierarchy (optional — present when NAPI provides it). */
    readonly hierarchy?: import("./napi-helpers.js").HierarchyNode;
    /** Analyzer warnings emitted during compilation. */
    readonly warnings?: string[];
}
export interface SimulatorOptions {
    /** Enable 4-state (X) simulation. Default: false. */
    fourState?: boolean;
    /** Ordered SystemVerilog plusargs; the leading + is optional. */
    plusargs?: string[];
    /**
     * Allow inferred latches in always_comb when no explicit inferred_latch
     * diagnostic level is set. Project diagnostics take precedence. Default: false.
     */
    allowInferredLatches?: boolean;
    /**
     * Promote recoverable diagnostics (inferred latches and other
     * compatibility fallbacks) from warnings to errors. Explicit per-code
     * project diagnostics take precedence. Default: false.
     */
    strict?: boolean;
    /** Path to write VCD waveform output. Mutually exclusive with \`fst\`. */
    vcd?: string;
    /**
     * Path to write FST waveform output (compressed binary, read natively
     * by GTKWave and Surfer). Mutually exclusive with \`vcd\`.
     */
    fst?: string;
    /**
     * Optimization level preset. Default: "O1".
     * - "O0": No SIR optimizations (except TailCallSplit). Fast compilation.
     * - "O1": All SIR optimizations enabled. Default.
     * - "O2": O1 + dead store elimination (PreserveTopPorts).
     */
    optLevel?: "O0" | "O1" | "O2";
    /**
     * Per-pass overrides applied on top of \`optLevel\`.
     * Each entry: "+sir:<pass_name>" to enable, "-sir:<pass_name>" to disable.
     *
     * Valid SIR passes: store_load_forwarding, hoist_common_branch_loads,
     * bit_extract_peephole, optimize_blocks, split_wide_commits, commit_sinking,
     * inline_commit_forwarding, eliminate_dead_working_stores, reschedule,
     * coalesce_stores, gvn, concat_folding, xor_chain_folding, vectorize_concat,
     * split_coalesced_stores, partial_forward, identity_store_bypass, if_conversion
     * (small pure if/else diamonds of clocked processes become muxes), tail_call_split,
     * derived_edge_units (generated units for the edges of gated and divided
     * clocks; "-sir:derived_edge_units" walks their plans instead, which
     * builds faster and ticks slower), partitioned_settle (settle only the
     * partitions of the combinational logic whose inputs changed; off unless
     * enabled with "+sir:partitioned_settle"), net_inlining (SystemVerilog
     * designs built with a dead store policy: combinational nets the policy
     * does not keep observable become part of the logic that reads them),
     * scheduler_callees (a native image's compiled scheduler calls its larger
     * bodies as functions of their own, which compile in parallel; on at
     * every level, "-sir:scheduler_callees" inlines them), next_state_dag
     * (schedule eligible two-state SystemVerilog registers from the
     * combinational dataflow graph, enabled at O2)
     *
     * @example ["-sir:reschedule", "+sir:gvn"]
     */
    passOverrides?: string[];
    /** Cranelift backend optimization level. Default: "speed". */
    craneliftOptLevel?: "none" | "speed" | "speedAndSize";
    /**
     * Register allocator algorithm for the Cranelift backend. Default: "backtracking".
     * - "backtracking": Slower compilation but generates better code with fewer spills.
     * - "singlePass": Much faster compilation but generates code with more register spills.
     */
    regallocAlgorithm?: "backtracking" | "singlePass";
    /**
     * Enable alias analysis in the Cranelift egraph optimization pass. Default: true.
     * Only effective when \`craneliftOptLevel\` is not "none".
     */
    enableAliasAnalysis?: boolean;
    /**
     * Enable the Cranelift IR verifier. Default: true.
     * Disabling saves compile time at the cost of less validation.
     */
    enableVerifier?: boolean;
    /** False-loop declarations to ignore during compilation. */
    falseLoops?: LoopBreak[];
    /** True-loop declarations with convergence limits. */
    trueLoops?: TrueLoopSpec[];
    /** Clock polarity. Default: "posedge". */
    clockType?: "posedge" | "negedge";
    /** Reset type. Default: "async_low". */
    resetType?: "async_high" | "async_low" | "sync_high" | "sync_low";
    /** Additional Veryl source to append to the main source code. */
    extraSource?: string;
    /** Top-level module parameter overrides. */
    parameters?: ParamOverride[];
    /**
     * Dead store elimination policy. Default: "off".
     * When \`optLevel\` is "O2", defaults to "preserveTopPorts" unless explicitly set.
     */
    deadStorePolicy?: "off" | "preserveTopPorts" | "preserveAllPorts";
    /**
     * Simulation threads, including the calling thread. Default: 1.
     *
     * With more than one thread, phases with enough independent work get
     * lane-partitioned alternatives that run concurrently; each is kept only
     * when it measures faster than its sequential version. Results are
     * identical to sequential simulation. Use at most the number of physical
     * cores.
     */
    threads?: number;
    /**
     * Compile threads: the SystemVerilog frontend, the SIR optimizer and
     * native code generation compile independent modules and units on up to
     * this many threads.
     * The compiled program is the same for every count. These are not the
     * simulation \`threads\`. Default: the available parallelism of the host.
     */
    compileThreads?: number;
    /**
     * Run tiered: execution starts on the interpreter immediately while the
     * host's compiled tier is prepared on a background thread, and the
     * simulation adopts it at the next safe point after compilation.
     * Default: false (compile up front before the first tick).
     *
     * Honored by \`Simulator.create\`, \`fromSource\`, and \`fromProject\`;
     * rejected by \`fromFrontendArtifact\`, the time-based \`Simulation\`
     * factories, and addons without tiered support (e.g. WASM).
     */
    tier?: boolean;
    /**
     * With \`tier\`, enable automatic direct JIT selection (default true).
     * Eligible single-threaded designs start on the direct interpreter on
     * native x86-64 and AArch64 hosts, where the compiler can promote hot
     * execution groups or the entire scheduler. Set \`false\` for whole-image
     * tiering, whose adoption \`tierCompiled()\` reports.
     */
    directJit?: boolean;
}
/** A parameter override for a top-level module parameter. */
export interface ParamOverride {
    name: string;
    value: number | bigint;
}
/** A resolved event reference for use with \`tick()\`. */
export interface EventHandle {
    readonly name: string;
    readonly id: number;
}
/** A transition of a clock or reset signal. */
export type ClockEdge = "posedge" | "negedge";
/** Sentinel representing all-X (unknown). X = (v=1, m=1) per bit. */
export declare const X: unique symbol;
/** Sentinel representing all-Z (high-impedance). Z = (v=0, m=1) per bit. */
export declare const Z: unique symbol;
/**
 * A 4-state value with explicit bit-level mask.
 *
 * Encoding per bit:
 * - \`(v=0, m=0)\` → 0
 * - \`(v=1, m=0)\` → 1
 * - \`(v=0, m=1)\` → Z (high-impedance)
 * - \`(v=1, m=1)\` → X (unknown)
 */
export interface FourStateValue {
    readonly __fourState: true;
    readonly value: bigint;
    readonly mask: bigint;
}
/** Values assignable to a writable 4-state signal. */
export type FourStateSignalValue = bigint | typeof X | typeof Z | FourStateValue;
/**
 * Construct a 4-state value with explicit value and mask.
 *
 * Mask bits set to 1 with value=1 indicate X (unknown).
 * Mask bits set to 1 with value=0 indicate Z (high-impedance).
 */
export declare function FourState(value: number | bigint, mask: number | bigint): FourStateValue;
export declare function isFourStateValue(v: unknown): v is FourStateValue;
/**
 * Thrown when a simulation helper exceeds its step budget.
 */
export declare class SimulationTimeoutError extends Error {
    readonly time: number;
    readonly steps: number;
    constructor(message: string, time: number, steps: number);
}
/** Specifies a false-loop to ignore during compilation. */
export interface LoopBreak {
    from: string;
    to: string;
}
/** Specifies a true-loop with a convergence iteration limit. */
export interface TrueLoopSpec extends LoopBreak {
    maxIter: number;
}
export {};
//# sourceMappingURL=types.d.ts.map`,"../../celox/dist/wasm-bridge.d.ts":`/**
 * WASM bridge for running simulation via browser WebAssembly.
 *
 * When the NAPI addon is compiled for wasm32 (no JIT backend), the
 * NativeSimulatorHandle exposes \`combWasmBytes()\` and \`eventWasmBytes(name)\`
 * instead of \`tick()\` / \`evalComb()\`.  This bridge instantiates those WASM
 * modules and presents a handle that is compatible with the existing
 * Simulator / DUT code.
 *
 * @module
 */
import type { FrontendSimulatorHandle, NativeSimulationHandle, NativeSimulatorHandle, WasmFrontendSimulatorHandle } from "./types.js";
/**
 * Handle shape returned by a wasm32-compiled NativeSimulatorHandle.
 * Extends the standard metadata getters with WASM bytecode accessors.
 */
export type RawWasmSimulatorHandle = WasmFrontendSimulatorHandle;
/**
 * Detect if a handle was produced by a wasm32-compiled addon.
 *
 * WASM handles expose \`combWasmBytes()\` instead of \`tick()\`.
 */
export declare function isWasmHandle(handle: FrontendSimulatorHandle): handle is RawWasmSimulatorHandle;
export declare function isWasmHandle(handle: NativeSimulationHandle): boolean;
export declare function isWasmHandle(handle: unknown): handle is RawWasmSimulatorHandle;
/** Result of creating a WASM simulator bridge. */
export interface WasmBridgeResult {
    /** Handle compatible with the existing Simulator code. */
    handle: NativeSimulatorHandle;
    /** The raw shared memory as a Uint8Array (backed by WebAssembly.Memory). */
    sharedMemory: Uint8Array;
}
/**
 * Create a NativeSimulatorHandle-compatible wrapper from a wasm32-compiled
 * NAPI handle.
 *
 * 1. Reads metadata (layout, events, sizes) from the raw handle.
 * 2. Creates a WebAssembly.Memory large enough for the simulation state.
 * 3. Synchronously compiles and instantiates the combinational and event
 *    WASM modules, importing the shared memory.
 * 4. Returns a handle whose \`tick()\` / \`evalComb()\` drive the WASM instances.
 *
 * @returns A bridge result with the wrapped handle and shared memory view.
 */
export declare function createWasmSimulatorBridge(raw: RawWasmSimulatorHandle): WasmBridgeResult;
/**
 * Asynchronous version of \`createWasmSimulatorBridge\` that uses
 * \`WebAssembly.compile()\` + \`WebAssembly.instantiate()\`.
 *
 * Preferred for large modules in browsers where synchronous compilation
 * may be rejected.
 */
export declare function createWasmSimulatorBridgeAsync(raw: RawWasmSimulatorHandle): Promise<WasmBridgeResult>;
//# sourceMappingURL=wasm-bridge.d.ts.map`,"../../celox/dist/wasm-edges.d.ts":`/**
 * Ticks and clock edges for simulators whose WASM event modules run in
 * JavaScript (browser and WASI builds).
 *
 * These follow the rules of the native \`Simulator\`, from the same build-time
 * plans (\`edgePlansJson()\` of the raw handle):
 *
 * - An edge runs the event's own domain when it is the domain's active edge.
 * - Clocks computed combinationally from the event's signal (such as
 *   \`clk & en\` or \`~clk\`) are judged from the state before the edge with the
 *   signal at its new level, and their domains evaluate together with the
 *   event's own, against the same state, before any of them commits.
 * - After the commit, every domain whose clock then moved to its active edge
 *   runs, in rounds, until no further edge appears: domains clocked from
 *   state, and gates the commit moved.
 * - An edge moves the signal and leaves it at its new level. \`tick\` is a
 *   clock period: the active edge, then the inactive edge.
 *
 * Gates are judged by settling the design with the signal at each level.
 *
 * In a four-state design, levels are 0, 1, x and z, and edges follow
 * IEEE 1800-2023 Table 9-2: a posedge leaves 0 or reaches 1, a negedge
 * leaves 1 or reaches 0, and a change between x and z is neither.
 *
 * @module
 */
/** The memory the kernels share. */
export interface EdgeMemory {
    readonly buffer: ArrayBuffer;
}
/** A one-bit event signal in the packed memory layout. */
export interface EdgePlanSignal {
    readonly offset: number;
    readonly width: number;
    /**
     * The signal keeps unknown bits; its mask follows the value byte.
     * Defaults to the plans' \`fourState\`.
     */
    readonly fourState?: boolean;
}
/** The active edge of a domain, or \`"any"\` for a domain of unknown kind. */
export type EdgePlanEdge = "posedge" | "negedge" | "any";
/** A derived event domain. */
export interface EdgePlanDomain {
    readonly event: string;
    readonly signal: EdgePlanSignal;
    readonly edge: EdgePlanEdge;
}
/** What an edge of one event runs besides the event's own domain. */
export interface EdgePlanEvent {
    readonly signal: EdgePlanSignal;
    readonly edge: EdgePlanEdge;
    readonly combRead: boolean;
    readonly domains: readonly EdgePlanDomain[];
    readonly gated: readonly EdgePlanDomain[];
}
/** Per event name, its edge plan (\`celox::EdgePlans\`). */
export interface EdgePlans {
    readonly fourState: boolean;
    readonly events: Readonly<Record<string, EdgePlanEvent>>;
}
/** One compiled kernel: runs a module's \`run\` export. */
export type KernelRun = () => void;
/** The kernels of one event domain. */
export interface EdgeKernels {
    /** Evaluate and commit the domain. */
    evalApply(): void;
    /** Evaluate the domain's next state without committing it. */
    evalOnly?(): void;
    /** Commit what \`evalOnly()\` evaluated. */
    apply?(): void;
}
/**
 * Kernels looked up by event name on first use and cached: \`evalApply(name)\`
 * runs the event's domain, \`phase(name, kind)\` one phase of its split
 * kernels. An event without a domain of its own (a clock that only drives a
 * gated clock) has no kernels.
 */
export declare function cachedEdgeKernels(evalApply: (name: string) => KernelRun | undefined, phase: (name: string, kind: "evalOnly" | "apply") => KernelRun | undefined): (name: string) => EdgeKernels | undefined;
/**
 * Edge execution over a shared memory and per-event kernels.
 */
export declare class WasmEdgeRunner {
    private readonly memory;
    private readonly plans;
    private readonly eventNames;
    private readonly kernels;
    private readonly evalComb;
    constructor(memory: EdgeMemory, plans: EdgePlans, events: Readonly<Record<string, number>>, kernels: (name: string) => EdgeKernels | undefined, evalComb: () => void);
    /** Whether ticks of the event can run derived domains. */
    hasDerived(eventId: number): boolean;
    /** Whether the event's active edge is a rising one. */
    activeEdgeIsRising(eventId: number): boolean;
    /** A clock period of the event's signal, as \`tick\`. */
    tick(eventId: number): void;
    /**
     * Move event signals at one instant; \`rising[i]\` gives the direction of
     * \`eventIds[i]\`. \`dirty\` says whether combinational logic has pending
     * changes. Returns whether combinational logic is settled afterwards:
     * moving a signal that combinational logic does not read, without running
     * a domain, leaves it as it was.
     */
    edges(eventIds: readonly number[], rising: readonly boolean[], dirty?: boolean): boolean;
    private run;
    /** Cascade rounds: run every domain whose clock moved to its active edge. */
    private rounds;
    /** Evaluate \`events\` against one state, then commit all of them. */
    private fire;
    private bytes;
    private byte;
    private fourState;
    /** The signal's edge level: 0, 1, or x (3) and z (2) while unknown. */
    private level;
    /** Move the signal to the edge level \`level\`. */
    private setLevel;
    private saveLevel;
    private restoreLevel;
    private name;
    private plan;
}
//# sourceMappingURL=wasm-edges.d.ts.map`});for(let e of E0(Tk))lk.typescriptDefaults.addExtraLib(e.content,e.filePath);var Ek=null;function eA(){let e=[];for(let t of fk.values())d0(t.path)&&e.push({path:t.path,content:t.model.getValue(),model:t.model});return e}function tA(){return eA().map(({content:e,path:t})=>({content:e,path:t}))}function nA(){return eA()[0]??null}function rA(){for(let e of eA()){let t=f0(e.content);if(t.length>0)return t[0]}return null}function iA(e){let t=e.replace(/\\/g,`/`);for(let e of eA())if(e.path===t||t.endsWith(`/${e.path}`)||e.path.endsWith(`/${t}`))return e.model;return null}function aA(e){if(e===`*`){let e=[];for(let[t,n]of fk)bk(t)&&e.push({path:t,source:n.model.getValue()});return e}let t=fk.get(e);return t?[{path:e,source:t.model.getValue()}]:[]}function oA(e,t=rA()??`Top`,n,r){Ek&&Ek.dispose();let i=r||dD(t,e),a=[`veryl`,`sv`,`svh`].map(e=>`
declare module "./${t}.${e}" {
${i}
}

declare module "../src/${t}.${e}" {
${i}
}
`).join(`
`);Ek=lk.typescriptDefaults.addExtraLib(a,`file:///celox-sim.d.ts`);let o=p0(t,eA(),n??nA()?.path);for(let e of o)lk.typescriptDefaults.addExtraLib(i,`file:///${e}`)}function sA(e){let t=[],n=/╭─\[(?:[\w./]+):(\d+):(\d+)\]/g,i=/[×✕⚠]\s+(.+)/g,a=[],o;for(;(o=i.exec(e))!==null;)a.push(o[1].trim());let s=(nA()?.content??``).split(`
`),c=0;for(;(o=n.exec(e))!==null;){let e=parseInt(o[1],10),n=parseInt(o[2],10),i=n+1,l=s[e-1];if(l){let e=l.substring(n-1).match(/^\w+/);e&&(i=n+e[0].length)}t.push({severity:r.Error,message:a[c]||`Veryl error`,startLineNumber:e,startColumn:n,endLineNumber:e,endColumn:i}),c++}if(t.length===0&&e.trim()){let n=e.match(/(?:Parse error|Unexpected token):\s*(.+?)(?:\n|$)/);n&&t.push({severity:r.Error,message:n[1],startLineNumber:1,startColumn:1,endLineNumber:1,endColumn:1})}return t}var cA,lA=0;function uA(){clearTimeout(cA);let e=++lA;cA=setTimeout(async()=>{xk();let t=nA(),n=t?.model??null,a=tA();if(pA&&a.length>0)try{let t=JSON.parse(await fA.genTsFromSourceLatest(a));if(e!==lA)return;let o=rA(),s=t.modules?.find(e=>e.moduleName===o)??t.modules?.[0];s?.ports&&oA(fD(s.ports),s.moduleName,s.sourceFile,l0(s.sourceFile??``)?s.dtsContent:void 0);{let e=e=>({severity:e.severity===`error`?r.Error:r.Warning,message:e.message+(e.help?`
${e.help}`:``)+(e.url?`
${e.url}`:``),startLineNumber:e.line,startColumn:e.column,endLineNumber:e.endLine??e.line,endColumn:e.endColumn??e.column+1}),a=(t.warnings||[]).flatMap(e=>sA(e)).map(e=>({...e,severity:r.Warning})),o=new Map;for(let r of t.diagnostics||[]){let t=typeof r.file==`string`&&iA(r.file)||n;if(!t)continue;let i=o.get(t)??[];i.push(e(r)),o.set(t,i)}n&&a.length>0&&o.set(n,[...o.get(n)??[],...a]);for(let e of eA())i.setModelMarkers(e.model,`veryl`,o.get(e.model)??[])}return}catch(t){if(e!==lA)return;if(n){let e=sA(t.message||String(t));i.setModelMarkers(n,`veryl`,e)}}if(e===lA&&t){let e=function(e){return l0(e.path)?x0(e.content):pD(e.content)}(t);Object.keys(e).length>0&&oA(e)}},500)}var dA=uA,fA=new c0,pA=!1;om(_g),om(fg);var mA=em;function hA(e){for(let t of e)wO(t,/^(?:Error|Fatal):/.test(t)?`log-error`:/^Warning:/.test(t)?`log-warn`:/^Info:/.test(t)?`log-info`:``)}async function gA(){pO.innerHTML=``,mO.disabled=!0,gO.textContent=`Compiling…`,ik=[],ak=[],nk=[],rk=null,tk.innerHTML=``,CO.classList.remove(`visible`),CO.textContent=``;let e=vO.value;if(!e){wO(`[error] No test file or SV module selected`,`log-error`),gO.textContent=`Error`,mO.disabled=!1;return}let t=yO.value.trim(),n=e2(e);if(n!==null){try{let e=tA();if(e.length===0)throw Error(`No HDL source file found`);let r=n2(t);gO.textContent=`Running…`;let i=performance.now(),a=await fA.runTimedTestbench(e,n,r),o=performance.now(),s=JSON.parse(a);wO(`[sv-tb] ${n} (${r.fourState?`4-state`:`2-state`}) — t=${s.time} (${(o-i).toFixed(0)}ms)`,`log-info`),Array.isArray(s.output)&&s.output.length>0&&hA(s.output),s.passed&&!s.error?(wO(`   PASS  ${n}`,`log-success`),wO(`
Tests       1 passed (1)
Time        ${(o-i).toFixed(0)}ms`,`log-success`),gO.textContent=`Done`):(wO(`   FAIL  ${n}`,`log-error`),s.error?wO(`         ${s.error}`,`log-error`):s.finished||wO(`         Testbench did not reach $finish`,`log-error`),wO(`
Tests       1 failed (1)
Time        ${(o-i).toFixed(0)}ms`,`log-error`),gO.textContent=`1 failed`)}catch(e){wO(`[error] ${e.message}`,`log-error`),gO.textContent=`Error`}finally{mO.disabled=!1}return}let r=aA(e);if(r.length===0)wO(`[error] No test files found`,`log-error`),gO.textContent=`Error`,mO.disabled=!1;else try{let e=tA();if(e.length===0)throw Error(`No HDL source file found`);let n=r.some(({source:e})=>/\b(?:Simulator|Simulation)\b/.test(e)),i=null,a=null,o,s=null;if(n){let t=rA();if(!t)throw Error(`No module found in HDL source`);let n=performance.now();s=await(async()=>{try{return JSON.parse(await fA.genTsFromSource(e))}catch{return null}})(),[i,a]=await Promise.all([fA.compile(e,t,{fourState:!1}),fA.compile(e,t,{fourState:!0})]),o=Object.values(i.layout).some(e=>e.type_kind===`string`)?(await l(async()=>{let{WasmRuntimeHeap:e}=await import(`./celox-wasm-loader-UQbz3Vnw.js`);return{WasmRuntimeHeap:e}},__vite__mapDeps([21,22]))).WasmRuntimeHeap:void 0,wO(`[compile] ${(performance.now()-n).toFixed(0)}ms — ${Object.keys(i.layout).length} signals, ${Object.keys(i.events).length} events`,`log-success`)}let c=(e,t,n)=>{ik.length===0&&ik.push(...t),ak.push({timestamp:e,values:n})},u=e=>{let t=e?.fourState===!0?a:i;if(!t)throw Error(`Simulator was not compiled for this run`);return t},d=(s?.modules||[]).map(e=>e.moduleName).filter(Boolean);if(d.length===0)for(let e of eA())d.push(...f0(e.content));let f={create(e,t){return uy(u(t),c,o?new o:void 0)}},p={create(e,t){return dy(u(t),c,o?new o:void 0)}},m={async run(t,n){let r=await fA.runTimedTestbench(e,t,n),i=JSON.parse(r);return Array.isArray(i.output)&&i.output.length>0&&hA(i.output),i}},h={};for(let e of d)h[e]={__celox_module:!0,name:e};let g={log:(...e)=>wO(e.map(String).join(` `)),warn:(...e)=>wO(e.map(String).join(` `),`log-warn`),error:(...e)=>wO(e.map(String).join(` `),`log-error`),info:(...e)=>wO(e.map(String).join(` `),`log-info`)},ee=null;if(t){let e=t.match(/(?:--grep|-t)\s+(?:"([^"]+)"|'([^']+)'|(\S+))/);e&&(ee=new RegExp(e[1]||e[2]||e[3],`i`))}let te=[];gO.textContent=`Running…`;for(let{path:e,source:t}of r){let n=cD(t,e),r=[];function i(e,t){r.push(e),t(),r.pop()}function a(t,n){te.push({name:t,fn:n,suite:[...r],file:e})}a.skip=(e,t)=>{},i.skip=(e,t)=>{};let o=[`describe`,`it`,`test`,`expect`,`beforeEach`,`afterEach`,`Simulator`,`Simulation`,`TimedTestbench`,`FourState`,`X`,`Z`,`console`,...d],s=[i,a,a,mA,()=>{},()=>{},f,p,m,nv,ev,tv,g,...d.map(e=>h[e])];Function(...o,n)(...s)}let ne=ee?te.filter(e=>{let t=[...e.suite,e.name].join(` > `);return ee.test(t)}):te,re=0,_=0,ie=te.length-ne.length,v=``,ae=performance.now();for(let e of ne){e.file!==v&&(wO(`
 ${e.file}`,`log-info`),v=e.file);let t=[...e.suite,e.name].join(` > `);ak=[];try{await e.fn(),re++,wO(`   PASS  ${t}`,`log-success`)}catch(e){_++,wO(`   FAIL  ${t}`,`log-error`),wO(`         ${e.message}`,`log-error`)}ok(t)}let oe=performance.now();wO(``,``);let se=[],ce=new Set(ne.map(e=>e.file));_>0&&se.push(`${ce.size} files`);let le=[];if(re>0&&le.push(`${re} passed`),_>0&&le.push(`${_} failed`),ie>0&&le.push(`${ie} skipped`),wO([`Test Files  ${ce.size} files`,`Tests       ${le.join(`, `)} (${te.length})`,`Time        ${(oe-ae).toFixed(0)}ms`].join(`
`),_>0?`log-error`:`log-success`),gO.textContent=_>0?`${_} failed`:`Done`,nk.length>0){tk.innerHTML=``;for(let e=0;e<nk.length;e++){let t=document.createElement(`option`);t.value=String(e),t.textContent=nk[e].label,tk.appendChild(t)}sk(0);let e=nk.reduce((e,t)=>e+t.trace.snapshots.length,0);CO.textContent=`${nk.length}`,CO.classList.add(`visible`),wO(`
[vcd] ${nk.length} trace(s), ${e} total snapshots`,`log-info`),EO(`waveform`)}}catch(e){wO(`[error] ${e.message}`,`log-error`),gO.textContent=`Error`}finally{mO.disabled=!1}}var _A=function(){let e=0,t=()=>{let t=++e;return()=>t===e},n=()=>{e++};return{begin:t,invalidate:n,async loadHash(e,r,i=Cy){if(!e.startsWith(`#share=`))return n(),!1;let a=t(),o=await i(e);return a()?o?(r.onApply(o),!0):(r.onInvalid?.(),!1):!1}}}();function vA(e){let t=r2[e];if(t){_A.invalidate(),gk(),mk(`Veryl.toml`,uO),mk(`celox.toml`,dO);for(let e of t.files)mk(e.path,e.content);t.testbench===void 0?t.files.length>0&&(vk(t.files[0].path),vO.value=Ey(t.top)):(mk(`test/${e}.test.ts`,t.testbench),vk(`test/${e}.test.ts`),vO.value=`*`),uA();return}let n=Ty[e];if(n){_A.invalidate(),gk(),mk(`Veryl.toml`,uO),mk(`celox.toml`,dO),mk(n.sourcePath,n.source),mk(`test/${e}.test.ts`,n.testbench),vk(`test/${e}.test.ts`),vO.value=`*`,uA();return}let r=fO[e];if(!r)return;_A.invalidate();let i=f0(r.veryl)[0]??e.charAt(0).toUpperCase()+e.slice(1),a=e;gk(),mk(`Veryl.toml`,r.verylToml??uO),mk(`celox.toml`,r.celoxToml??dO),mk(`src/${i}.veryl`,r.veryl),mk(`test/${a}.test.ts`,r.testbench),vk(`test/${a}.test.ts`),vO.value=`*`,uA()}function yA(){let e={};for(let[t,n]of fk)e[t]=n.model.getValue();let t={v:1,files:e};return pk&&Object.hasOwn(e,pk)&&(t.active=pk),vO.value&&vO.value!==`*`&&(t.target=vO.value),yO.value.trim()&&(t.args=yO.value),t}function bA(e){gk();for(let[t,n]of Object.entries(e.files))mk(t,n);let t=Object.keys(e.files)[0],n=e.active&&fk.has(e.active)?e.active:t;n?vk(n):yk(),vO.value=function(e,t){return e&&t.includes(e)?e:t.includes(`*`)?`*`:t[0]??`*`}(e.target,[...vO.options].map(e=>e.value)),yO.value=e.args??``,_O.value=``,uA()}var xA=null;async function SA(){try{let e=_A.begin(),t=await Sy(yA());if(!e())return;let n=`${window.location.origin}${window.location.pathname}${t}`;window.history.replaceState(null,``,t);let r=!1;if(navigator.clipboard?.writeText)try{await navigator.clipboard.writeText(n),r=!0}catch{r=!1}hO.textContent=r?`Copied!`:`Link updated`,xA!==null&&window.clearTimeout(xA),xA=window.setTimeout(()=>{hO.textContent=`Share`,xA=null},1800),wO(r?`Shareable playground link copied to clipboard.`:`Updated the page URL with a shareable playground link.`,`log-info`)}catch(e){wO(`Could not create share link: ${e instanceof Error?e.message:String(e)}`,`log-error`)}}async function CA(e){await _A.loadHash(e,{onApply:bA,onInvalid:()=>{wO(`Ignoring invalid or truncated share link in URL.`,`log-error`)}})}var wA=new Set([...Object.keys(fO),...Object.keys(Ty),...Object.keys(r2)]);_O.addEventListener(`change`,()=>{_O.value&&(vA(_O.value),window.location.hash.startsWith(`#share=`)&&window.history.replaceState(null,``,`${window.location.pathname}${window.location.search}`))}),mO.addEventListener(`click`,gA),hO.addEventListener(`click`,()=>{SA()}),window.addEventListener(`hashchange`,()=>{CA(window.location.hash)}),document.addEventListener(`keydown`,e=>{(e.ctrlKey||e.metaKey)&&e.key===`Enter`&&!mO.disabled&&gA()});var TA=function(e,t){let n=new URLSearchParams(e).get(`example`);return n&&t.has(n)?n:null}(window.location.search,wA)??`adder`;vA(TA),_O.value=TA,window.location.hash.startsWith(`#share=`)&&CA(window.location.hash),dA(),function(){function e(t){if(typeof t==`string`)return t;if(!t||typeof t.messageText!=`string`)return``;let n=Array.isArray(t.next)?t.next.map(t=>e(t)).filter(Boolean).join(`
`):``;return n?`${t.messageText}
${n}`:t.messageText}globalThis.__CELOX_PLAYGROUND_TEST_API__={loadExample:vA,setFileContent(e,t){let n=hk(e);if(!n)throw Error(`File not found: ${e}`);n.model.setValue(t)},getModelMarkers(e){let t=hk(e);if(!t)throw Error(`File not found: ${e}`);return i.getModelMarkers({resource:t.model.uri}).map(e=>({code:typeof e.code==`object`?e.code.value:e.code,message:e.message,severity:e.severity,startLineNumber:e.startLineNumber,startColumn:e.startColumn,endLineNumber:e.endLineNumber,endColumn:e.endColumn}))},async getTypeScriptDiagnostics(t){let n=hk(t);if(!n)throw Error(`File not found: ${t}`);let i=await(await lk.getTypeScriptWorker())(n.model.uri),a=n.model.uri.toString(),[o,s,c]=await Promise.all([i.getSemanticDiagnostics(a),i.getSyntacticDiagnostics(a),i.getSuggestionDiagnostics(a)]);return[...o,...s,...c].map(t=>{let i=typeof t.start==`number`?t.start:0,a=typeof t.length==`number`?t.length:0,o=n.model.getPositionAt(i),s=n.model.getPositionAt(i+a);return{code:t.code,message:e(t.messageText),severity:r.Error,startLineNumber:o.lineNumber,startColumn:o.column,endLineNumber:s.lineNumber,endColumn:s.column}})},getTypeScriptFilePaths(){return[...fk.keys()].filter(e=>e.endsWith(`.ts`)||e.endsWith(`.tsx`))},getStatusText(){return gO.textContent??``}}}(),async function(){try{await fA.ready,pA=!0,gO.textContent=`Ready`,mO.disabled=!1,dA()}catch(e){gO.textContent=`Failed`,wO(`[error] Failed to load WASM: ${e.message}`,`log-error`)}}();