const __vite__mapDeps=(i,m=__vite__mapDeps,d=(m.f||(m.f=["assets/freemarker2-Bf3f6YnD.js","assets/editor.api-COc04mSV.js","assets/editor-tbFMNpCN.css","assets/handlebars-CcWNDO6j.js","assets/html-CsOsdYiq.js","assets/javascript-DS8uVmM6.js","assets/typescript-C62TI7GB.js","assets/liquid-ifDS2x9G.js","assets/mdx-C0-QAkH3.js","assets/python-DIyzAYNS.js","assets/razor-8dcufk_L.js","assets/typescript-BmMKbpGz.js","assets/xml-pt25-HDV.js","assets/yaml-BI_CPO5a.js","assets/cssMode-BtQ_v--S.js","assets/workers-D2hql679.js","assets/toggleHighContrast-DFC0ygPt.js","assets/toggleHighContrast-ByPUNj4h.css","assets/lspLanguageFeatures-z6HOyHk9.js","assets/htmlMode-DZJuvCqc.js","assets/jsonMode-6iBB6DJ-.js","assets/celox-wasm-loader-DyaG-3Wx.js","assets/rolldown-runtime-9C0vUP4u.js"])))=>i.map(i=>d[i]);
import{i as e,t}from"./rolldown-runtime-9C0vUP4u.js";import{a as n,n as r,o as i,r as a,s as o,t as s}from"./editor.api-COc04mSV.js";import{t as c}from"./toggleHighContrast-DFC0ygPt.js";import{r as l,t as u}from"./register-B8_fZX0A.js";(function(){let e=document.createElement(`link`).relList;if(e&&e.supports&&e.supports(`modulepreload`))return;for(let e of document.querySelectorAll(`link[rel="modulepreload"]`))t(e);new MutationObserver(e=>{for(let n of e)if(n.type===`childList`)for(let e of n.addedNodes)e.tagName===`LINK`&&e.rel===`modulepreload`&&t(e)}).observe(document,{childList:!0,subtree:!0});function t(e){var t;if(e.ep)return;e.ep=!0;let n=(t={},e.integrity&&(t.integrity=e.integrity),e.referrerPolicy&&(t.referrerPolicy=e.referrerPolicy),t.credentials=e.crossOrigin===`use-credentials`?`include`:e.crossOrigin===`anonymous`?`omit`:`same-origin`,t);fetch(e.href,n)}})();var d=e=>String(e);d.open=d.close=``;var f=()=>d,p=`\x1B[39m`,m=`\x1B[49m`,h=(e,t,n,r,i)=>{let a=``,o=0;do a+=e.substring(o,r)+n,o=r+i,r=e.indexOf(t,o);while(~r);return a+e.substring(o)},g=(e,t,n=e,r=e.length)=>{let i=t.length,a=a=>{let o=a+``,s=o.indexOf(t,r);return~s?e+h(o,t,n,s,i)+t:e+o+t};return a.open=e,a.close=t,a},ee=(e,t)=>g(e,t,e,5),te=e=>{let t=e.charCodeAt(0)===35?e.slice(1):e,n=parseInt(t,16)||0;return t.length<6?`${(n>>8&15)*17};${(n>>4&15)*17};${(n&15)*17}`:`${n>>16&255};${n>>8&255};${n&255}`};function ne(e){let t=e?g:f;return{isColorSupported:e,reset:t(`\x1B[0m`,`\x1B[0m`),bold:t(`\x1B[1m`,`\x1B[22m`,`\x1B[22m\x1B[1m`),dim:t(`\x1B[2m`,`\x1B[22m`,`\x1B[22m\x1B[2m`),italic:t(`\x1B[3m`,`\x1B[23m`),underline:t(`\x1B[4m`,`\x1B[24m`),inverse:t(`\x1B[7m`,`\x1B[27m`),hidden:t(`\x1B[8m`,`\x1B[28m`),strikethrough:t(`\x1B[9m`,`\x1B[29m`),black:t(`\x1B[30m`,p),red:t(`\x1B[31m`,p),green:t(`\x1B[32m`,p),yellow:t(`\x1B[33m`,p),blue:t(`\x1B[34m`,p),magenta:t(`\x1B[35m`,p),cyan:t(`\x1B[36m`,p),white:t(`\x1B[37m`,p),gray:t(`\x1B[90m`,p),bgBlack:t(`\x1B[40m`,m),bgRed:t(`\x1B[41m`,m),bgGreen:t(`\x1B[42m`,m),bgYellow:t(`\x1B[43m`,m),bgBlue:t(`\x1B[44m`,m),bgMagenta:t(`\x1B[45m`,m),bgCyan:t(`\x1B[46m`,m),bgWhite:t(`\x1B[47m`,m),blackBright:t(`\x1B[90m`,p),redBright:t(`\x1B[91m`,p),greenBright:t(`\x1B[92m`,p),yellowBright:t(`\x1B[93m`,p),blueBright:t(`\x1B[94m`,p),magentaBright:t(`\x1B[95m`,p),cyanBright:t(`\x1B[96m`,p),whiteBright:t(`\x1B[97m`,p),bgBlackBright:t(`\x1B[100m`,m),bgRedBright:t(`\x1B[101m`,m),bgGreenBright:t(`\x1B[102m`,m),bgYellowBright:t(`\x1B[103m`,m),bgBlueBright:t(`\x1B[104m`,m),bgMagentaBright:t(`\x1B[105m`,m),bgCyanBright:t(`\x1B[106m`,m),bgWhiteBright:t(`\x1B[107m`,m),rgb:e?(e,t,n)=>ee(`[38;2;${e};${t};${n}m`,p):f,bgRgb:e?(e,t,n)=>ee(`[48;2;${e};${t};${n}m`,m):f,hex:e?e=>ee(`[38;2;${te(e)}m`,p):f,bgHex:e?e=>ee(`[48;2;${te(e)}m`,m):f}}function re(){let e=typeof process<`u`?process:void 0,t=e?.env||{},n=t.FORCE_TTY!==`false`,r=e?.argv||[];return!(`NO_COLOR`in t||r.includes(`--no-color`))&&(`FORCE_COLOR`in t||r.includes(`--color`)||e?.platform===`win32`||n&&t.TERM!==`dumb`||`CI`in t)||typeof window<`u`&&!!window.chrome}var _=function({force:e}={}){return ne(e||re())}();function ie(e,t){return t.forEach(function(t){t&&typeof t!=`string`&&!Array.isArray(t)&&Object.keys(t).forEach(function(n){if(n!=="default"&&!(n in e)){var r=Object.getOwnPropertyDescriptor(t,n);Object.defineProperty(e,n,r.get?r:{enumerable:!0,get:function(){return t[n]}})}})}),Object.freeze(e)}function v(e,t){let n=Object.keys(e),r=t===null?n:n.sort(t);if(Object.getOwnPropertySymbols)for(let t of Object.getOwnPropertySymbols(e))Object.getOwnPropertyDescriptor(e,t).enumerable&&r.push(t);return r}function ae(e,t,n,r,i,a,o=`: `,s){let c=``,l=0,u=e.next();if(!u.done){c+=t.spacingOuter;let d=n+t.indent;for(;!u.done;){if(c+=d,l++===t.maxWidth){c+=typeof s==`number`?`…(${s-l+1})`:`…`;break}let n=a(u.value[0],t,d,r,i),f=a(u.value[1],t,d,r,i);c+=n+o+f,(u=e.next()).done?t.min||(c+=`,`):c+=`,${t.spacingInner}`}c+=t.spacingOuter+n}return c}function oe(e,t,n,r,i,a,o){let s=``,c=0,l=e.next();if(!l.done){s+=t.spacingOuter;let u=n+t.indent;for(;!l.done;){if(s+=u,c++===t.maxWidth){s+=typeof o==`number`?`…(${o-c+1})`:`…`;break}s+=a(l.value,t,u,r,i),(l=e.next()).done?t.min||(s+=`,`):s+=`,${t.spacingInner}`}s+=t.spacingOuter+n}return s}function se(e,t,n,r,i,a){let o=``;e=e instanceof ArrayBuffer?new DataView(e):e;let s=e=>e instanceof DataView,c=s(e)?e.byteLength:e.length;if(c>0){o+=t.spacingOuter;let l=n+t.indent;for(let n=0;n<c;n++){if(o+=l,n===t.maxWidth){o+=`…(${c-n})`;break}(s(e)||n in e)&&(o+=a(s(e)?e.getInt8(n):e[n],t,l,r,i)),n<c-1?o+=`,${t.spacingInner}`:t.min||(o+=`,`)}o+=t.spacingOuter+n}return o}function ce(e,t,n,r,i,a,o=t.compareKeys){let s=``,c=v(e,o);if(c.length>0){s+=t.spacingOuter;let o=n+t.indent;for(let n=0;n<c.length;n++){if(s+=o,n===t.maxWidth){s+=`…(${c.length-n})`;break}let l=c[n],u=!t.quoteKeys&&ue(l)?l:a(l,t,o,r,i),d=a(e[l],t,o,r,i);s+=`${u}: ${d}`,n<c.length-1?s+=`,${t.spacingInner}`:t.min||(s+=`,`)}s+=t.spacingOuter+n}return s}var le=/^[a-z_]\w*$/i;function ue(e){return typeof e==`string`&&e!==`__proto__`&&le.test(e)}var de=typeof Symbol==`function`&&Symbol.for?Symbol.for(`jest.asymmetricMatcher`):1267621,fe=` `,pe={serialize:(e,t,n,r,i,a)=>{let o=e.toString();if(o===`ArrayContaining`||o===`ArrayNotContaining`)return++r>t.maxDepth?`[${o}]`:`${o+fe}[${se(e.sample,t,n,r,i,a)}]`;if(o===`ObjectContaining`||o===`ObjectNotContaining`)return++r>t.maxDepth?`[${o}]`:`${o+fe}{${ce(e.sample,t,n,r,i,a)}}`;if(o===`StringMatching`||o===`StringNotMatching`||o===`StringContaining`||o===`StringNotContaining`)return o+fe+a(e.sample,t,n,r,i);if(typeof e.toAsymmetricMatcher!=`function`)throw TypeError(`Asymmetric matcher ${e.constructor.name} does not implement toAsymmetricMatcher()`);return e.toAsymmetricMatcher().replaceAll(`
`,`
${n}`)},test:e=>e&&e.$$typeof===de},me=` `,he=new Set([`DOMStringMap`,`NamedNodeMap`]),ge=/^(?:HTML\w*Collection|NodeList)$/,_e={serialize:(e,t,n,r,i,a)=>{let o=e.constructor.name;return++r>t.maxDepth?`[${o}]`:(t.min?``:o+me)+(he.has(o)?`{${ce(e.constructor.name===`NamedNodeMap`?[...e].reduce((e,t)=>(e[t.name]=t.value,e),{}):{...e},t,n,r,i,a)}}`:`[${se([...e],t,n,r,i,a)}]`)},test:e=>{var t;return e&&e.constructor&&!!e.constructor.name&&(t=e.constructor.name,he.has(t)||ge.test(t))}};function ve(e){return e.replaceAll(`<`,`&lt;`).replaceAll(`>`,`&gt;`)}function ye(e,t,n,r,i,a,o){let s=r+n.indent,c=n.colors;return e.map(e=>{let l=t[e];if(typeof l==`string`&&l[0]===`_`&&l.startsWith(`__vitest_`)&&/__vitest_\d+__/.test(l))return``;let u=o(l,n,s,i,a);return typeof l!=`string`&&(u.includes(`
`)&&(u=n.spacingOuter+s+u+n.spacingOuter+r),u=`{${u}}`),`${n.spacingInner+r+c.prop.open+e+c.prop.close}=${c.value.open}${u}${c.value.close}`}).join(``)}function be(e,t,n,r,i,a){return e.map(e=>t.spacingOuter+n+(typeof e==`string`?xe(e,t):a(e,t,n,r,i))).join(``)}function xe(e,t){let n=t.colors.content;return n.open+ve(e)+n.close}function Se(e,t,n,r,i){let a=r.colors.tag;return`${a.open}<${e}${t&&a.close+t+r.spacingOuter+i+a.open}${n?`>${a.close}${n}${r.spacingOuter}${i}${a.open}</${e}`:`${t&&!r.min?``:` `}/`}>${a.close}`}function Ce(e,t){let n=t.colors.tag;return`${n.open}<${e}${n.close} …${n.open} />${n.close}`}var we=1,Te=3,Ee=8,et=11,tt=/^(?:(?:HTML|SVG)\w*)?Element$/;function nt(e){let t=e.constructor.name,{nodeType:n,tagName:r}=e,i=typeof r==`string`&&r.includes(`-`)||function(e){try{return typeof e.hasAttribute==`function`&&e.hasAttribute(`is`)}catch{return!1}}(e);return n===we&&(tt.test(t)||i)||n===Te&&t===`Text`||n===Ee&&t===`Comment`||n===et&&t===`DocumentFragment`}var rt=e=>e?.constructor?.name&&nt(e);function it(e){return e.nodeType===et}function at(e,t){let n=e.filter(e=>e.nodeType!==Te||(e.data||``).trim().length>0);return t&&(n=n.filter(t)),n}function ot(e,t,n,r,i,a,o){if(e.nodeType===Te)return xe(e.data,t);if(e.nodeType===Ee)return function(e,t){let n=t.colors.comment;return`${n.open}<!--${ve(e)}-->${n.close}`}(e.data,t);let s=it(e)?`DocumentFragment`:e.tagName.toLowerCase();if(++r>t.maxDepth)return Ce(s,t);let c=Array.prototype.slice.call(e.childNodes||e.children),l=it(e)||!e.shadowRoot?[]:Array.prototype.slice.call(e.shadowRoot.children),u=o?at(c,o):c,d=o?at(l,o):l;return Se(s,ye(it(e)?[]:Array.from(e.attributes,e=>e.name).sort(),it(e)?{}:[...e.attributes].reduce((e,t)=>(e[t.name]=t.value,e),{}),t,n+t.indent,r,i,a),(d.length>0?function(e,t,n,r,i,a){return t.printShadowRoot===!1?``:[`${t.spacingOuter+n}#shadow-root`,be(e,t,n+t.indent,r,i,a)].join(``)}(d,t,n+t.indent,r,i,a):``)+be(u,t,n+t.indent,r,i,a),t,n)}var st={serialize:(e,t,n,r,i,a)=>ot(e,t,n,r,i,a),test:rt},ct=`@@__IMMUTABLE_ITERABLE__@@`,lt=`@@__IMMUTABLE_LIST__@@`,ut=`@@__IMMUTABLE_KEYED__@@`,dt=`@@__IMMUTABLE_MAP__@@`,ft=`@@__IMMUTABLE_ORDERED__@@`,pt=`@@__IMMUTABLE_RECORD__@@`,mt=`@@__IMMUTABLE_SEQ__@@`,ht=`@@__IMMUTABLE_SET__@@`,gt=`@@__IMMUTABLE_STACK__@@`,_t=e=>`Immutable.${e}`,vt=e=>`[${e}]`,yt=` `,bt=`…`;function xt(e){let t=0;return{next(){if(t<e._keys.length){let n=e._keys[t++];return{done:!1,value:[n,e.get(n)]}}return{done:!0,value:void 0}}}}function St(e,t,n,r,i,a){let o=_t(`Seq`);return++r>t.maxDepth?vt(o):e[ut]?`${o+yt}{${e._iter||e._object?ae(e.entries(),t,n,r,i,a):bt}}`:`${o+yt}[${e._iter||e._array||e._collection||e._iterable?oe(e.values(),t,n,r,i,a):bt}]`}function Ct(e,t,n,r,i,a,o){return++r>t.maxDepth?vt(_t(o)):`${_t(o)+yt}[${oe(e.values(),t,n,r,i,a)}]`}var wt={serialize:(e,t,n,r,i,a)=>e[dt]?function(e,t,n,r,i,a,o){return++r>t.maxDepth?vt(_t(o)):`${_t(o)+yt}{${ae(e.entries(),t,n,r,i,a)}}`}(e,t,n,r,i,a,e[ft]?`OrderedMap`:`Map`):e[lt]?Ct(e,t,n,r,i,a,`List`):e[ht]?Ct(e,t,n,r,i,a,e[ft]?`OrderedSet`:`Set`):e[gt]?Ct(e,t,n,r,i,a,`Stack`):e[mt]?St(e,t,n,r,i,a):function(e,t,n,r,i,a){let o=_t(e._name||`Record`);return++r>t.maxDepth?vt(o):`${o+yt}{${ae(xt(e),t,n,r,i,a)}}`}(e,t,n,r,i,a),test:e=>e&&(e[ct]===!0||e[pt]===!0)};function Tt(e){return e&&e.__esModule&&Object.prototype.hasOwnProperty.call(e,`default`)?e.default:e}var Et={exports:{}},en={},tn,nn,rn=(nn||(nn=1,Et.exports=function(){if(tn)return en;tn=1;var e=Symbol.for(`react.transitional.element`),t=Symbol.for(`react.portal`),n=Symbol.for(`react.fragment`),r=Symbol.for(`react.strict_mode`),i=Symbol.for(`react.profiler`),a=Symbol.for(`react.consumer`),o=Symbol.for(`react.context`),s=Symbol.for(`react.forward_ref`),c=Symbol.for(`react.suspense`),l=Symbol.for(`react.suspense_list`),u=Symbol.for(`react.memo`),d=Symbol.for(`react.lazy`),f=Symbol.for(`react.view_transition`),p=Symbol.for(`react.client.reference`);function m(p){if(typeof p==`object`&&p){var m=p.$$typeof;switch(m){case e:switch(p=p.type){case n:case i:case r:case c:case l:case f:return p;default:switch(p&&=p.$$typeof){case o:case s:case d:case u:case a:return p;default:return m}}case t:return m}}}return en.ContextConsumer=a,en.ContextProvider=o,en.Element=e,en.ForwardRef=s,en.Fragment=n,en.Lazy=d,en.Memo=u,en.Portal=t,en.Profiler=i,en.StrictMode=r,en.Suspense=c,en.SuspenseList=l,en.isContextConsumer=function(e){return m(e)===a},en.isContextProvider=function(e){return m(e)===o},en.isElement=function(t){return typeof t==`object`&&!!t&&t.$$typeof===e},en.isForwardRef=function(e){return m(e)===s},en.isFragment=function(e){return m(e)===n},en.isLazy=function(e){return m(e)===d},en.isMemo=function(e){return m(e)===u},en.isPortal=function(e){return m(e)===t},en.isProfiler=function(e){return m(e)===i},en.isStrictMode=function(e){return m(e)===r},en.isSuspense=function(e){return m(e)===c},en.isSuspenseList=function(e){return m(e)===l},en.isValidElementType=function(e){return!!(typeof e==`string`||typeof e==`function`||e===n||e===i||e===r||e===c||e===l||e===f||typeof e==`object`&&e&&(e.$$typeof===d||e.$$typeof===u||e.$$typeof===o||e.$$typeof===a||e.$$typeof===s||e.$$typeof===p||e.getModuleId!==void 0))},en.typeOf=m,en}()),Et.exports),an=ie({__proto__:null,default:Tt(rn)},[rn]),on={exports:{}},y={},sn,cn,ln=(cn||(cn=1,on.exports=function(){if(sn)return y;sn=1;var e=Symbol.for(`react.element`),t=Symbol.for(`react.portal`),n=Symbol.for(`react.fragment`),r=Symbol.for(`react.strict_mode`),i=Symbol.for(`react.profiler`),a=Symbol.for(`react.provider`),o=Symbol.for(`react.context`),s=Symbol.for(`react.server_context`),c=Symbol.for(`react.forward_ref`),l=Symbol.for(`react.suspense`),u=Symbol.for(`react.suspense_list`),d=Symbol.for(`react.memo`),f=Symbol.for(`react.lazy`),p=Symbol.for(`react.offscreen`),m=Symbol.for(`react.module.reference`);function h(p){if(typeof p==`object`&&p){var m=p.$$typeof;switch(m){case e:switch(p=p.type){case n:case i:case r:case l:case u:return p;default:switch(p&&=p.$$typeof){case s:case o:case c:case f:case d:case a:return p;default:return m}}case t:return m}}}return y.ContextConsumer=o,y.ContextProvider=a,y.Element=e,y.ForwardRef=c,y.Fragment=n,y.Lazy=f,y.Memo=d,y.Portal=t,y.Profiler=i,y.StrictMode=r,y.Suspense=l,y.SuspenseList=u,y.isAsyncMode=function(){return!1},y.isConcurrentMode=function(){return!1},y.isContextConsumer=function(e){return h(e)===o},y.isContextProvider=function(e){return h(e)===a},y.isElement=function(t){return typeof t==`object`&&!!t&&t.$$typeof===e},y.isForwardRef=function(e){return h(e)===c},y.isFragment=function(e){return h(e)===n},y.isLazy=function(e){return h(e)===f},y.isMemo=function(e){return h(e)===d},y.isPortal=function(e){return h(e)===t},y.isProfiler=function(e){return h(e)===i},y.isStrictMode=function(e){return h(e)===r},y.isSuspense=function(e){return h(e)===l},y.isSuspenseList=function(e){return h(e)===u},y.isValidElementType=function(e){return!!(typeof e==`string`||typeof e==`function`||e===n||e===i||e===r||e===l||e===u||e===p||typeof e==`object`&&e&&(e.$$typeof===f||e.$$typeof===d||e.$$typeof===a||e.$$typeof===o||e.$$typeof===c||e.$$typeof===m||e.getModuleId!==void 0))},y.typeOf=h,y}()),on.exports),un=ie({__proto__:null,default:Tt(ln)},[ln]),dn=Object.fromEntries([`isAsyncMode`,`isConcurrentMode`,`isContextConsumer`,`isContextProvider`,`isElement`,`isForwardRef`,`isFragment`,`isLazy`,`isMemo`,`isPortal`,`isProfiler`,`isStrictMode`,`isSuspense`,`isSuspenseList`,`isValidElementType`].map(e=>[e,t=>un[e](t)||an[e](t)]));function fn(e,t=[]){if(Array.isArray(e))for(let n of e)fn(n,t);else e!=null&&e!==!1&&e!==``&&t.push(e);return t}function pn(e){let t=e.type;if(typeof t==`string`)return t;if(typeof t==`function`)return t.displayName||t.name||`Unknown`;if(dn.isFragment(e))return`React.Fragment`;if(dn.isSuspense(e))return`React.Suspense`;if(typeof t==`object`&&t){if(dn.isContextProvider(e))return`Context.Provider`;if(dn.isContextConsumer(e))return`Context.Consumer`;if(dn.isForwardRef(e)){if(t.displayName)return t.displayName;let e=t.render.displayName||t.render.name||``;return e===``?`ForwardRef`:`ForwardRef(${e})`}if(dn.isMemo(e)){let e=t.displayName||t.type.displayName||t.type.name||``;return e===``?`Memo`:`Memo(${e})`}}return`UNDEFINED`}var mn={serialize:(e,t,n,r,i,a)=>++r>t.maxDepth?Ce(pn(e),t):Se(pn(e),ye(function(e){let{props:t}=e;return Object.keys(t).filter(e=>e!==`children`&&t[e]!==void 0).sort()}(e),e.props,t,n+t.indent,r,i,a),be(fn(e.props.children),t,n+t.indent,r,i,a),t,n),test:e=>e!=null&&dn.isElement(e)},hn=typeof Symbol==`function`&&Symbol.for?Symbol.for(`react.test.json`):0xea71357,gn={serialize:(e,t,n,r,i,a)=>++r>t.maxDepth?Ce(e.type,t):Se(e.type,e.props?ye(function(e){let{props:t}=e;return t?Object.keys(t).filter(e=>t[e]!==void 0).sort():[]}(e),e.props,t,n+t.indent,r,i,a):``,e.children?be(e.children,t,n+t.indent,r,i,a):``,t,n),test:e=>e&&e.$$typeof===hn},_n=Object.prototype.toString,vn=Date.prototype.toISOString,yn=Error.prototype.toString,bn=RegExp.prototype.toString;function xn(e){return typeof e.constructor==`function`&&e.constructor.name||`Object`}var Sn=/^Symbol\((.*)\)(.*)$/,Cn=/\n/g,wn=class extends Error{constructor(e,t){super(e),this.stack=t,this.name=this.constructor.name}};function Tn(e){return e===`[object Array]`||e===`[object ArrayBuffer]`||e===`[object DataView]`||e===`[object Float32Array]`||e===`[object Float64Array]`||e===`[object Int8Array]`||e===`[object Int16Array]`||e===`[object Int32Array]`||e===`[object Uint8Array]`||e===`[object Uint8ClampedArray]`||e===`[object Uint16Array]`||e===`[object Uint32Array]`}function En(e,t){return t?`[Function ${e.name||`anonymous`}]`:`[Function]`}function er(e){return Symbol.prototype.toString.call(e).replace(Sn,`Symbol($1)`)}function tr(e){return`[${yn.call(e)}]`}function nr(e,t,n,r,i){if(e===!0||e===!1)return`${e}`;if(e===void 0)return`undefined`;if(e===null)return`null`;let a=typeof e;if(a===`number`)return Object.is(e,-0)?`-0`:String(e);if(a===`bigint`)return function(e){return String(`${e}n`)}(e);if(a===`string`){let t=i?`'`:`"`;if(r){let n=i?/['\\]/g:/["\\]/g;return`${t}${e.replaceAll(n,`\\$&`)}${t}`}return`${t}${e}${t}`}if(a===`function`)return En(e,t);if(a===`symbol`)return er(e);let o=_n.call(e);return o===`[object WeakMap]`?`WeakMap {}`:o===`[object WeakSet]`?`WeakSet {}`:o===`[object Function]`||o===`[object GeneratorFunction]`?En(e,t):o===`[object Symbol]`?er(e):o===`[object Date]`?Number.isNaN(+e)?`Date { NaN }`:vn.call(e):o===`[object Error]`?tr(e):o===`[object RegExp]`?n?bn.call(e).replaceAll(/[$()*+.?[\\\]^{|}]/g,`\\$&`):bn.call(e):e instanceof Error?tr(e):null}function rr(e,t,n,r,i,a){if(i.includes(e))return`[Circular]`;(i=[...i]).push(e);let o=++r>t.maxDepth,s=t.min;if(t.callToJSON&&!o&&e.toJSON&&typeof e.toJSON==`function`&&!a)return cr(e.toJSON(),t,n,r,i,!0);let c=_n.call(e);return c===`[object Arguments]`?o?`[Arguments]`:`${s?``:`Arguments `}[${se(e,t,n,r,i,cr)}]`:Tn(c)?o?`[${e.constructor.name}]`:`${!t.printBasicPrototype&&e.constructor.name===`Array`?``:`${e.constructor.name} `}[${se(e,t,n,r,i,cr)}]`:c===`[object Map]`?o?`[Map]`:`Map {${ae(e.entries(),t,n,r,i,cr,` => `,e.size)}}`:c===`[object Set]`?o?`[Set]`:`Set {${oe(e.values(),t,n,r,i,cr,e.size)}}`:o||function(e){return typeof window<`u`&&e===window}(e)?`[${xn(e)}]`:`${!t.printBasicPrototype&&xn(e)===`Object`?``:`${xn(e)} `}{${ce(e,t,n,r,i,cr)}}`}var ir={test:e=>e&&e instanceof Error,serialize(e,t,n,r,i,a){if(i.includes(e))return`[Circular]`;i=[...i,e];let o=++r>t.maxDepth,{message:s,cause:c,...l}=e,u={message:s,...c===void 0?{}:{cause:c},...e instanceof AggregateError?{errors:e.errors}:{},...l},d=e.name===`Error`?xn(e):e.name;return o?`[${d}]`:`${d} {${ce(u,t,n,r,i,a,null)}}`}};function ar(e){return e.serialize!=null}function or(e,t,n,r,i,a){let o;try{o=ar(e)?e.serialize(t,n,r,i,a,cr):e.print(t,e=>cr(e,n,r,i,a),e=>{let t=r+n.indent;return t+e.replaceAll(Cn,`
${t}`)},{edgeSpacing:n.spacingOuter,min:n.min,spacing:n.spacingInner},n.colors)}catch(e){throw new wn(e.message,e.stack)}if(typeof o!=`string`)throw TypeError(`pretty-format: Plugin must return type "string" but instead returned "${typeof o}".`);return o}function sr(e,t){for(let n of e)try{if(n.test(t))return n}catch(e){throw new wn(e.message,e.stack)}return null}function cr(e,t,n,r,i,a){let o,s=sr(t.plugins,e);if(s!==null)o=or(s,e,t,n,r,i);else{let s=nr(e,t.printFunctionName,t.escapeRegex,t.escapeString,t.singleQuote);o=s===null?rr(e,t,n,r,i,a):s}return t._outputLengthPerDepth[r]??=0,t._outputLengthPerDepth[r]+=o.length,t._outputLengthPerDepth[r]>t.maxOutputLength&&(t.maxDepth=0),o}var lr={comment:`gray`,content:`reset`,prop:`yellow`,tag:`cyan`,value:`green`},ur=Object.keys(lr),dr={callToJSON:!0,compareKeys:void 0,escapeRegex:!1,escapeString:!0,highlight:!1,indent:2,maxDepth:1/0,maxOutputLength:1e6,maxWidth:1/0,min:!1,plugins:[],printBasicPrototype:!0,printFunctionName:!0,printShadowRoot:!0,theme:lr,singleQuote:!1,quoteKeys:!0,spacingInner:`
`,spacingOuter:`
`};function fr(e){for(let t of Object.keys(e))if(!Object.hasOwn(dr,t))throw Error(`pretty-format: Unknown option "${t}".`);if(e.min&&e.indent!==void 0&&e.indent!==0)throw Error(`pretty-format: Options "min" and "indent" cannot be used together.`)}function pr(){return ur.reduce((e,t)=>{let n=lr[t],r=n&&_[n];if(r&&typeof r.close==`string`&&typeof r.open==`string`)e[t]=r;else throw Error(`pretty-format: Option "theme" has a key "${t}" whose value "${n}" is undefined in ansi-styles.`);return e},Object.create(null))}function mr(e){return{callToJSON:e?.callToJSON??dr.callToJSON,colors:e?.highlight?pr():ur.reduce((e,t)=>(e[t]={close:``,open:``},e),Object.create(null)),compareKeys:typeof e?.compareKeys==`function`||e?.compareKeys===null?e.compareKeys:dr.compareKeys,escapeRegex:function(e){return e?.escapeRegex??dr.escapeRegex}(e),escapeString:function(e){return e?.escapeString??dr.escapeString}(e),indent:e?.min?``:function(e){return Array.from({length:e+1}).join(` `)}(e?.indent??dr.indent),maxDepth:e?.maxDepth??dr.maxDepth,maxWidth:e?.maxWidth??dr.maxWidth,min:e?.min??dr.min,plugins:e?.plugins??dr.plugins,printBasicPrototype:e?.printBasicPrototype??!e?.min,printFunctionName:function(e){return e?.printFunctionName??dr.printFunctionName}(e),printShadowRoot:e?.printShadowRoot??!0,spacingInner:e?.spacingInner??(e?.min?` `:`
`),spacingOuter:e?.spacingOuter??(e?.min?``:`
`),singleQuote:e?.singleQuote??dr.singleQuote,quoteKeys:e?.quoteKeys??dr.quoteKeys,maxOutputLength:e?.maxOutputLength??dr.maxOutputLength,_outputLengthPerDepth:[]}}function hr(e,t){t&&fr(t);let n=mr(t),r=sr(n.plugins,e);if(r!==null)return or(r,e,n,``,0,[]);let i=nr(e,n.printFunctionName,n.escapeRegex,n.escapeString,n.singleQuote);return i===null?rr(e,n,``,0,[]):i}var gr={AsymmetricMatcher:pe,DOMCollection:_e,DOMElement:st,Immutable:wt,ReactElement:mn,ReactTestComponent:gn,Error:ir},{AsymmetricMatcher:_r,DOMCollection:vr,DOMElement:yr,Immutable:br,ReactElement:xr,ReactTestComponent:Sr}=gr,Cr=[Sr,xr,yr,vr,br,_r];function wr(e,t=10,{maxLength:n,filterNode:r,...i}={}){let a=n??1e4,o,s=typeof r==`string`?Tr(r):r,c=s?[Sr,xr,function(e){return{test:rt,serialize:(t,n,r,i,a,o)=>ot(t,n,r,i,a,o,e)}}(s),vr,br,_r]:Cr;try{o=hr(e,{maxDepth:t,escapeString:!1,plugins:c,...i})}catch{o=hr(e,{callToJSON:!1,maxDepth:t,escapeString:!1,plugins:c,...i})}return o.length>=a&&t>1?wr(e,Math.floor(Math.min(t,2**53-1)/2),{maxLength:n,filterNode:r,...i}):o}function Tr(e){return t=>{if(t.nodeType===8)return!1;if(t.nodeType===1&&t.matches)try{return!t.matches(e)}catch{}return!0}}function Er(e,t){let{truncate:n,multiline:r,...i}=t??{},a={singleQuote:!0,quoteKeys:!1,min:!0,spacingInner:` `,spacingOuter:` `,printBasicPrototype:!1,compareKeys:null,...r?{min:!1,spacingInner:void 0,spacingOuter:void 0}:{}},o=n??0,s=wr(e,void 0,{...a,...i,maxLength:o||void 0});if(o===0||s.length<=o)return s;let c=Object.prototype.toString.call(e);if(typeof e==`string`){let e=o-1;return e>0&&function(e){return e>=`\ud800`&&e<=`\udbff`}(s[e-1])&&--e,`'${s.slice(1,e)}…'`}return c===`[object Array]`||c===`[object Object]`||c===`[object Set]`||c===`[object Map]`?function(e,t,n){function r(t){return wr(e,void 0,{...n,maxWidth:t})}return r(ei(0,t,e=>r(e).length<=t))}(e,o,{...a,...i,maxDepth:1}):wr(e,void 0,{...a,...i,maxDepth:0})}function ei(e,t,n){for(;e+1<t;){let r=Math.floor((e+t)/2);n(r)?e=r:t=r}return e}function ti(e,t,n){let r=typeof e;if(!n.includes(r))throw TypeError(`${t} value must be ${n.join(` or `)}, received "${r}"`)}function ni(e){return typeof e==`object`&&!!e&&!Array.isArray(e)}function ri(e){return Object.prototype.toString.apply(e).slice(8,-1)}function ii(e){let t=new Set;return e===Object.prototype||e===Function.prototype||e===RegExp.prototype?[]:(function(e,t){let n=typeof t==`function`?t:e=>t.add(e);Object.getOwnPropertyNames(e).forEach(n),Object.getOwnPropertySymbols(e).forEach(n)}(e,t),Array.from(t))}var ai={forceWritable:!1};function oi(e,t=ai){return si(e,new WeakMap,t)}function si(e,t,n=ai){let r,i;if(t.has(e))return t.get(e);if(Array.isArray(e)){for(i=Array.from({length:r=e.length}),t.set(e,i);r--;)i[r]=si(e[r],t,n);return i}if(Object.prototype.toString.call(e)===`[object Object]`){i=Object.create(Object.getPrototypeOf(e)),t.set(e,i);let r=ii(e);for(let a of r){let r=Object.getOwnPropertyDescriptor(e,a);if(!r)continue;let o=si(e[a],t,n);n.forceWritable?Object.defineProperty(i,a,{enumerable:r.enumerable,configurable:!0,writable:!0,value:o}):`get`in r?Object.defineProperty(i,a,{...r,get(){return o}}):Object.defineProperty(i,a,{...r,value:o})}return i}return e}function ci(){}function li(e){let t=e%10,n=e%100;return t===1&&n!==11?`${e}st`:t===2&&n!==12?`${e}nd`:t===3&&n!==13?`${e}rd`:`${e}th`}var ui=class{0;1;constructor(e,t){this[0]=e,this[1]=t}};function di(e,t){if(!e||!t||e.charAt(0)!==t.charAt(0))return 0;let n=0,r=Math.min(e.length,t.length),i=r,a=0;for(;n<i;)e.substring(a,i)===t.substring(a,i)?a=n=i:r=i,i=Math.floor((r-n)/2+n);return i}function fi(e,t){if(!e||!t||e.charAt(e.length-1)!==t.charAt(t.length-1))return 0;let n=0,r=Math.min(e.length,t.length),i=r,a=0;for(;n<i;)e.substring(e.length-i,e.length-a)===t.substring(t.length-i,t.length-a)?a=n=i:r=i,i=Math.floor((r-n)/2+n);return i}function pi(e,t){let n=e.length,r=t.length;if(n===0||r===0)return 0;n>r?e=e.substring(n-r):n<r&&(t=t.substring(0,n));let i=Math.min(n,r);if(e===t)return i;let a=0,o=1;for(;;){let n=e.substring(i-o),r=t.indexOf(n);if(r===-1)return a;o+=r,(r===0||e.substring(i-o)===t.substring(0,o))&&(a=o,o++)}}function mi(e){let t=!1,n=[],r=0,i=null,a=0,o=0,s=0,c=0,l=0;for(;a<e.length;)e[a][0]===0?(n[r++]=a,o=c,s=l,l=c=0,i=e[a][1]):(e[a][0]===1?c+=e[a][1].length:l+=e[a][1].length,i&&i.length<=Math.max(o,s)&&i.length<=Math.max(c,l)&&(e.splice(n[r-1],0,new ui(-1,i)),e[n[r-1]+1][0]=1,r--,r--,a=r>0?n[r-1]:-1,l=c=s=o=0,i=null,t=!0)),a++;for(t&&xi(e),bi(e),a=1;a<e.length;){if(e[a-1][0]===-1&&e[a][0]===1){let t=e[a-1][1],n=e[a][1],r=pi(t,n),i=pi(n,t);r>=i?(r>=t.length/2||r>=n.length/2)&&(e.splice(a,0,new ui(0,n.substring(0,r))),e[a-1][1]=t.substring(0,t.length-r),e[a+1][1]=n.substring(r),a++):(i>=t.length/2||i>=n.length/2)&&(e.splice(a,0,new ui(0,t.substring(0,i))),e[a-1][0]=1,e[a-1][1]=n.substring(0,n.length-i),e[a+1][0]=-1,e[a+1][1]=t.substring(i),a++),a++}a++}}var hi=/[^a-z0-9]/i,gi=/\s/,_i=/[\r\n]/,vi=/\n\r?\n$/,yi=/^\r?\n\r?\n/;function bi(e){let t=1;for(;t<e.length-1;){if(e[t-1][0]===0&&e[t+1][0]===0){let n=e[t-1][1],r=e[t][1],i=e[t+1][1],a=fi(n,r);if(a){let e=r.substring(r.length-a);n=n.substring(0,n.length-a),r=e+r.substring(0,r.length-a),i=e+i}let o=n,s=r,c=i,l=Si(n,r)+Si(r,i);for(;r.charAt(0)===i.charAt(0);){n+=r.charAt(0),r=r.substring(1)+i.charAt(0),i=i.substring(1);let e=Si(n,r)+Si(r,i);e>=l&&(l=e,o=n,s=r,c=i)}e[t-1][1]!==o&&(o?e[t-1][1]=o:(e.splice(t-1,1),t--),e[t][1]=s,c?e[t+1][1]=c:(e.splice(t+1,1),t--))}t++}}function xi(e){e.push(new ui(0,``));let t=0,n=0,r=0,i=``,a=``,o;for(;t<e.length;)switch(e[t][0]){case 1:r++,a+=e[t][1],t++;break;case-1:n++,i+=e[t][1],t++;break;case 0:n+r>1?(n!==0&&r!==0&&((o=di(a,i))!==0&&(t-n-r>0&&e[t-n-r-1][0]===0?e[t-n-r-1][1]+=a.substring(0,o):(e.splice(0,0,new ui(0,a.substring(0,o))),t++),a=a.substring(o),i=i.substring(o)),(o=fi(a,i))!==0&&(e[t][1]=a.substring(a.length-o)+e[t][1],a=a.substring(0,a.length-o),i=i.substring(0,i.length-o))),t-=n+r,e.splice(t,n+r),i.length&&(e.splice(t,0,new ui(-1,i)),t++),a.length&&(e.splice(t,0,new ui(1,a)),t++),t++):t!==0&&e[t-1][0]===0?(e[t-1][1]+=e[t][1],e.splice(t,1)):t++,n=r=0,a=i=``}e.at(-1)?.[1]===``&&e.pop();let s=!1;for(t=1;t<e.length-1;)e[t-1][0]===0&&e[t+1][0]===0&&(e[t][1].substring(e[t][1].length-e[t-1][1].length)===e[t-1][1]?(e[t][1]=e[t-1][1]+e[t][1].substring(0,e[t][1].length-e[t-1][1].length),e[t+1][1]=e[t-1][1]+e[t+1][1],e.splice(t-1,1),s=!0):e[t][1].substring(0,e[t+1][1].length)===e[t+1][1]&&(e[t-1][1]+=e[t+1][1],e[t][1]=e[t][1].substring(e[t+1][1].length)+e[t+1][1],e.splice(t+1,1),s=!0)),t++;s&&xi(e)}function Si(e,t){if(!e||!t)return 6;let n=e.charAt(e.length-1),r=t.charAt(0),i=n.match(hi),a=r.match(hi),o=i&&n.match(gi),s=a&&r.match(gi),c=o&&n.match(_i),l=s&&r.match(_i),u=c&&e.match(vi),d=l&&t.match(yi);return u||d?5:c||l?4:i&&!o&&s?3:o||s?2:i||a?1:0}var Ci=`Compared values have no visual difference.`,wi="Compared values serialize to the same structure.\nPrinting internal object structure without calling `toJSON` instead.",Ti={},Ei,ea=function(e){return e&&e.__esModule&&Object.prototype.hasOwnProperty.call(e,`default`)?e.default:e}(function(){if(Ei)return Ti;Ei=1,Object.defineProperty(Ti,"__esModule",{value:!0}),Ti.default=function(e,r,i,a){l(`aLength`,e),l(`bLength`,r),u(`isCommon`,i),u(`foundSubsequence`,a);let o=t(0,e,0,r,i);if(o!==0&&a(o,0,0),e!==o||r!==o){let t=o,s=o,l=n(t,e-1,s,r-1,i),u=e-l,d=r-l,f=o+l;e!==f&&r!==f&&c(0,t,u,s,d,!1,[{foundSubsequence:a,isCommon:i}],[0],[0],{aCommonFollowing:0,aCommonPreceding:0,aEndPreceding:0,aStartFollowing:0,bCommonFollowing:0,bCommonPreceding:0,bEndPreceding:0,bStartFollowing:0,nChangeFollowing:0,nChangePreceding:0,nCommonFollowing:0,nCommonPreceding:0}),l!==0&&a(l,u,d)}};let e=`diff-sequences`,t=(e,t,n,r,i)=>{let a=0;for(;e<t&&n<r&&i(e,n);)e+=1,n+=1,a+=1;return a},n=(e,t,n,r,i)=>{let a=0;for(;e<=t&&n<=r&&i(t,r);)--t,--r,a+=1;return a},r=(e,n,r,i,a,o,s)=>{let c=0,l=-e,u=o[c],d=u;o[c]+=t(u+1,n,i+u-l+1,r,a);let f=e<s?e:s;for(c+=1,l+=2;c<=f;c+=1,l+=2){if(c!==e&&d<o[c])u=o[c];else if(u=d+1,n<=u)return c-1;d=o[c],o[c]=u+t(u+1,n,i+u-l+1,r,a)}return s},i=(e,t,r,i,a,o,s)=>{let c=0,l=e,u=o[c],d=u;o[c]-=n(t,u-1,r,i+u-l-1,a);let f=e<s?e:s;for(c+=1,l-=2;c<=f;c+=1,l-=2){if(c!==e&&o[c]<d)u=o[c];else if((u=d-1)<t)return c-1;d=o[c],o[c]=u-n(t,u-1,r,i+u-l-1,a)}return s},a=(e,r,i,a,o,s,c,l,u,d,f)=>{let p=a-r,m=i-r,h=o-a-m,g=-h-(e-1),ee=-h+(e-1),te=0,ne=e<l?e:l;for(let l=0,m=-e;l<=ne;l+=1,m+=2){let ne=l===0||l!==e&&te<c[l],re=ne?c[l]:te,_=ne?re:re+1,ie=p+_-m,v=t(_+1,i,ie+1,o,s),ae=_+v;if(te=c[l],c[l]=ae,g<=m&&m<=ee){let t=(e-1-(m+h))/2;if(t<=d&&u[t]-1<=ae){let t=p+re-(ne?m+1:m-1),c=n(r,re,a,t,s),l=re-c,u=t-c,d=l+1,h=u+1;f.nChangePreceding=e-1,e-1===d+h-r-a?(f.aEndPreceding=r,f.bEndPreceding=a):(f.aEndPreceding=d,f.bEndPreceding=h),f.nCommonPreceding=c,c!==0&&(f.aCommonPreceding=d,f.bCommonPreceding=h),f.nCommonFollowing=v,v!==0&&(f.aCommonFollowing=_+1,f.bCommonFollowing=ie+1);let g=ae+1,ee=ie+v+1;return f.nChangeFollowing=e-1,e-1===i+o-g-ee?(f.aStartFollowing=i,f.bStartFollowing=o):(f.aStartFollowing=g,f.bStartFollowing=ee),!0}}}return!1},o=(e,r,i,a,o,s,c,l,u,d,f)=>{let p=o-i,m=i-r,h=o-a-m,g=h-e,ee=h+e,te=0,ne=e<d?e:d;for(let d=0,m=e;d<=ne;d+=1,m-=2){let ne=d===0||d!==e&&u[d]<te,re=ne?u[d]:te,_=ne?re:re-1,ie=p+_-m,v=n(r,_-1,a,ie-1,s),ae=_-v;if(te=u[d],u[d]=ae,g<=m&&m<=ee){let n=(e+(m-h))/2;if(n<=l&&ae-1<=c[n]){let n=ie-v;if(f.nChangePreceding=e,e===ae+n-r-a?(f.aEndPreceding=r,f.bEndPreceding=a):(f.aEndPreceding=ae,f.bEndPreceding=n),f.nCommonPreceding=v,v!==0&&(f.aCommonPreceding=ae,f.bCommonPreceding=n),f.nChangeFollowing=e-1,e===1)f.nCommonFollowing=0,f.aStartFollowing=i,f.bStartFollowing=o;else{let n=p+re-(ne?m-1:m+1),r=t(re,i,n,o,s);f.nCommonFollowing=r,r!==0&&(f.aCommonFollowing=re,f.bCommonFollowing=n);let a=re+r,c=n+r;e-1===i+o-a-c?(f.aStartFollowing=i,f.bStartFollowing=o):(f.aStartFollowing=a,f.bStartFollowing=c)}return!0}}}return!1},s=(t,n,s,c,l,u,d,f,p)=>{let m=c-n,h=l-s,g=s-n,ee=l-c,te=ee-g,ne=g,re=g;if(d[0]=n-1,f[0]=s,te%2==0){let e=(t||te)/2,a=(g+ee)/2;for(let t=1;t<=a;t+=1)if(ne=r(t,s,l,m,u,d,ne),t<e)re=i(t,n,c,h,u,f,re);else if(o(t,n,s,c,l,u,d,ne,f,re,p))return}else{let e=((t||te)+1)/2,o=(g+ee+1)/2,_=1;for(ne=r(_,s,l,m,u,d,ne),_+=1;_<=o;_+=1)if(re=i(_-1,n,c,h,u,f,re),_<e)ne=r(_,s,l,m,u,d,ne);else if(a(_,n,s,c,l,u,d,ne,f,re,p))return}throw Error(`${e}: no overlap aStart=${n} aEnd=${s} bStart=${c} bEnd=${l}`)},c=(e,t,n,r,i,a,o,l,u,d)=>{if(i-r<n-t){if((a=!a)&&o.length===1){let{foundSubsequence:e,isCommon:t}=o[0];o[1]={foundSubsequence:(t,n,r)=>{e(t,r,n)},isCommon:(e,n)=>t(n,e)}}let e=t,s=n;t=r,n=i,r=e,i=s}let{foundSubsequence:f,isCommon:p}=o[+!!a];s(e,t,n,r,i,p,l,u,d);let{nChangePreceding:m,aEndPreceding:h,bEndPreceding:g,nCommonPreceding:ee,aCommonPreceding:te,bCommonPreceding:ne,nCommonFollowing:re,aCommonFollowing:_,bCommonFollowing:ie,nChangeFollowing:v,aStartFollowing:ae,bStartFollowing:oe}=d;t<h&&r<g&&c(m,t,h,r,g,a,o,l,u,d),ee!==0&&f(ee,te,ne),re!==0&&f(re,_,ie),ae<n&&oe<i&&c(v,ae,n,oe,i,a,o,l,u,d)},l=(t,n)=>{if(typeof n!=`number`)throw TypeError(`${e}: ${t} typeof ${typeof n} is not a number`);if(!Number.isSafeInteger(n))throw RangeError(`${e}: ${t} value ${n} is not a safe integer`);if(n<0)throw RangeError(`${e}: ${t} value ${n} is a negative integer`)},u=(t,n)=>{let r=typeof n;if(r!==`function`)throw TypeError(`${e}: ${t} typeof ${r} is not a function`)};return Ti}());function ta(e,t,n,r,i,a){return e.length===0?r===` `?t&&a.length!==0?n(`${r} ${a}`):``:n(r):n(`${r} ${function(e,t){return e.replace(/\s+$/,e=>t(e))}(e,i)}`)}function na(e,t,{aColor:n,aIndicator:r,changeLineTrailingSpaceColor:i,emptyFirstOrLastLinePlaceholder:a}){return ta(e,t,n,r,i,a)}function ra(e,t,{bColor:n,bIndicator:r,changeLineTrailingSpaceColor:i,emptyFirstOrLastLinePlaceholder:a}){return ta(e,t,n,r,i,a)}function ia(e,t,{commonColor:n,commonIndicator:r,commonLineTrailingSpaceColor:i,emptyFirstOrLastLinePlaceholder:a}){return ta(e,t,n,r,i,a)}function aa(e,t,n,r,{patchColor:i}){return i(`@@ -${e+1},${t-e} +${n+1},${r-n} @@`)}function oa(e,t){let n=e.length,r=t.contextLines,i=r+r,a=n,o=!1,s=0,c=0;for(;c!==n;){let t=c;for(;c!==n&&e[c][0]===0;)c+=1;if(t!==c){if(t===0)c>r&&(a-=c-r,o=!0);else if(c===n){let e=c-t;e>r&&(a-=e-r,o=!0)}else{let e=c-t;e>i&&(a-=e-i,s+=1)}}for(;c!==n&&e[c][0]!==0;)c+=1}let l=s!==0||o;s===0?o&&(a+=1):a+=s+1;let u=a-1,d=[],f=0;l&&d.push(``);let p=0,m=0,h=0,g=0,ee=e=>{let n=d.length;d.push(ia(e,n===0||n===u,t)),h+=1,g+=1},te=e=>{let n=d.length;d.push(na(e,n===0||n===u,t)),h+=1},ne=e=>{let n=d.length;d.push(ra(e,n===0||n===u,t)),g+=1};for(c=0;c!==n;){let a=c;for(;c!==n&&e[c][0]===0;)c+=1;if(a!==c){if(a===0){c>r&&(a=c-r,m=p=a,h=p,g=m);for(let t=a;t!==c;t+=1)ee(e[t][1])}else if(c===n){let t=c-a>r?a+r:c;for(let n=a;n!==t;n+=1)ee(e[n][1])}else{let n=c-a;if(n>i){let o=a+r;for(let t=a;t!==o;t+=1)ee(e[t][1]);d[f]=aa(p,h,m,g,t),f=d.length,d.push(``);let s=n-i;p=h+s,m=g+s,h=p,g=m;for(let t=c-r;t!==c;t+=1)ee(e[t][1])}else for(let t=a;t!==c;t+=1)ee(e[t][1])}}for(;c!==n&&e[c][0]===-1;)te(e[c][1]),c+=1;for(;c!==n&&e[c][0]===1;)ne(e[c][1]),c+=1}return l&&(d[f]=aa(p,h,m,g,t)),d.join(`
`)}function sa(e,t){return e.map((e,n,r)=>{let i=e[1],a=n===0||n===r.length-1;switch(e[0]){case-1:return na(i,a,t);case 1:return ra(i,a,t);default:return ia(i,a,t)}}).join(`
`)}var ca=e=>e,la=5,ua=0;function da(){return{aAnnotation:`Expected`,aColor:_.green,aIndicator:`-`,bAnnotation:`Received`,bColor:_.red,bIndicator:`+`,changeColor:_.inverse,changeLineTrailingSpaceColor:ca,commonColor:_.dim,commonIndicator:` `,commonLineTrailingSpaceColor:ca,compareKeys:void 0,contextLines:la,emptyFirstOrLastLinePlaceholder:``,expand:!1,includeChangeCounts:!1,omitAnnotationLines:!1,patchColor:_.yellow,printBasicPrototype:!1,truncateThreshold:ua,truncateAnnotation:`... Diff result is truncated`,truncateAnnotationColor:ca}}function fa(e={}){var t,n;return{...da(),...e,compareKeys:(t=e.compareKeys)&&typeof t==`function`?t:void 0,contextLines:typeof(n=e.contextLines)==`number`&&Number.isSafeInteger(n)&&n>=0?n:la}}function pa(e){return e.length===1&&e[0].length===0}function ma(e){let t=0,n=0;return e.forEach(e=>{switch(e[0]){case-1:t+=1;break;case 1:n+=1}}),{a:t,b:n}}function ha({aAnnotation:e,aColor:t,aIndicator:n,bAnnotation:r,bColor:i,bIndicator:a,includeChangeCounts:o,omitAnnotationLines:s},c){if(s)return``;let l=``,u=``;if(o){let t=String(c.a),i=String(c.b),o=r.length-e.length,s=` `.repeat(Math.max(0,o)),d=` `.repeat(Math.max(0,-o)),f=i.length-t.length,p=` `.repeat(Math.max(0,f)),m=` `.repeat(Math.max(0,-f));l=`${s}  ${n} ${p}${t}`,u=`${d}  ${a} ${m}${i}`}let d=`${n} ${e}${l}`,f=`${a} ${r}${u}`;return`${t(d)}
${i(f)}

`}function ga(e,t,n){return ha(n,ma(e))+(n.expand?sa(e,n):oa(e,n))+(t?n.truncateAnnotationColor(`
${n.truncateAnnotation}`):``)}function _a(e,t,n){let r=fa(n),[i,a]=ya(pa(e)?[]:e,pa(t)?[]:t,r);return ga(i,a,r)}function va(e,t,n,r,i){if(pa(e)&&pa(n)&&(e=[],n=[]),pa(t)&&pa(r)&&(t=[],r=[]),e.length!==n.length||t.length!==r.length)return _a(e,t,i);let[a,o]=ya(n,r,i),s=0,c=0;return a.forEach(n=>{switch(n[0]){case-1:n[1]=e[s],s+=1;break;case 1:n[1]=t[c],c+=1;break;default:n[1]=t[c],s+=1,c+=1}}),ga(a,o,fa(i))}function ya(e,t,n){let r=n?.truncateThreshold??!1,i=Math.max(Math.floor(n?.truncateThreshold??0),0),a=r?Math.min(e.length,i):e.length,o=r?Math.min(t.length,i):t.length,s=a!==e.length||o!==t.length,c=(n,r)=>e[n]===t[r],l=[],u=0,d=0;for(ea(a,o,c,(n,r,i)=>{for(;u!==r;u+=1)l.push(new ui(-1,e[u]));for(;d!==i;d+=1)l.push(new ui(1,t[d]));for(;n!==0;--n,u+=1,d+=1)l.push(new ui(0,t[d]))});u!==a;u+=1)l.push(new ui(-1,e[u]));for(;d!==o;d+=1)l.push(new ui(1,t[d]));return[l,s]}function ba(e){if(e===void 0)return`undefined`;if(e===null)return`null`;if(Array.isArray(e))return`array`;if(typeof e==`boolean`)return`boolean`;if(typeof e==`function`)return`function`;if(typeof e==`number`)return`number`;if(typeof e==`string`)return`string`;if(typeof e==`bigint`)return`bigint`;if(typeof e==`object`){if(e!=null){if(e.constructor===RegExp)return`regexp`;if(e.constructor===Map)return`map`;if(e.constructor===Set)return`set`;if(e.constructor===Date)return`date`}return`object`}if(typeof e==`symbol`)return`symbol`;throw Error(`value of unknown type: ${e}`)}function xa(e){return e.includes(`\r
`)?`\r
`:`
`}function Sa(e,t,n){let r=n?.truncateThreshold??!1,i=Math.max(Math.floor(n?.truncateThreshold??0),0),a=e.length,o=t.length;if(r){let n=e.includes(`
`),r=t.includes(`
`),s=xa(e),c=xa(t),l=n?`${e.split(s,i).join(s)}
`:e,u=r?`${t.split(c,i).join(c)}
`:t;a=l.length,o=u.length}let s=a!==e.length||o!==t.length,c=(n,r)=>e[n]===t[r],l=0,u=0,d=[];return ea(a,o,c,(n,r,i)=>{l!==r&&d.push(new ui(-1,e.slice(l,r))),u!==i&&d.push(new ui(1,t.slice(u,i))),l=r+n,u=i+n,d.push(new ui(0,t.slice(i,u)))}),l!==a&&d.push(new ui(-1,e.slice(l))),u!==o&&d.push(new ui(1,t.slice(u))),[d,s]}function Ca(e,t,n){return t.reduce((t,r)=>t+(r[0]===0?r[1]:r[0]===e&&r[1].length!==0?n(r[1]):``),``)}var wa=class{op;line;lines;changeColor;constructor(e,t){this.op=e,this.line=[],this.lines=[],this.changeColor=t}pushSubstring(e){this.pushDiff(new ui(this.op,e))}pushLine(){this.lines.push(this.line.length===1?this.line[0][0]===this.op?this.line[0]:new ui(this.op,this.line[0][1]):new ui(this.op,Ca(this.op,this.line,this.changeColor))),this.line.length=0}isLineEmpty(){return this.line.length===0}pushDiff(e){this.line.push(e)}align(e){let t=e[1];if(t.includes(`
`)){let e=t.split(`
`),n=e.length-1;e.forEach((e,t)=>{t<n?(this.pushSubstring(e),this.pushLine()):e.length!==0&&this.pushSubstring(e)})}else this.pushDiff(e)}moveLinesTo(e){this.isLineEmpty()||this.pushLine(),e.push(...this.lines),this.lines.length=0}},Ta=class{deleteBuffer;insertBuffer;lines;constructor(e,t){this.deleteBuffer=e,this.insertBuffer=t,this.lines=[]}pushDiffCommonLine(e){this.lines.push(e)}pushDiffChangeLines(e){let t=e[1].length===0;(!t||this.deleteBuffer.isLineEmpty())&&this.deleteBuffer.pushDiff(e),(!t||this.insertBuffer.isLineEmpty())&&this.insertBuffer.pushDiff(e)}flushChangeLines(){this.deleteBuffer.moveLinesTo(this.lines),this.insertBuffer.moveLinesTo(this.lines)}align(e){let t=e[0],n=e[1];if(n.includes(`
`)){let e=n.split(`
`),r=e.length-1;e.forEach((e,n)=>{if(n===0){let n=new ui(t,e);this.deleteBuffer.isLineEmpty()&&this.insertBuffer.isLineEmpty()?(this.flushChangeLines(),this.pushDiffCommonLine(n)):(this.pushDiffChangeLines(n),this.flushChangeLines())}else n<r?this.pushDiffCommonLine(new ui(t,e)):e.length!==0&&this.pushDiffChangeLines(new ui(t,e))})}else this.pushDiffChangeLines(e)}getLines(){return this.flushChangeLines(),this.lines}};function Ea(e,t){let n=new wa(-1,t),r=new wa(1,t),i=new Ta(n,r);return e.forEach(e=>{switch(e[0]){case-1:n.align(e);break;case 1:r.align(e);break;default:i.align(e)}}),i.getLines()}function eo(e,t){if(t){let t=e.length-1;return e.some((e,n)=>e[0]===0&&(n!==t||e[1]!==`
`))}return e.some(e=>e[0]===0)}function to(e,t,n){if(e!==t&&e.length!==0&&t.length!==0){let r=e.includes(`
`)||t.includes(`
`),[i,a]=no(r?`${e}
`:e,r?`${t}
`:t,!0,n);if(eo(i,r)){let e=fa(n);return ga(Ea(i,e.changeColor),a,e)}}return _a(e.split(`
`),t.split(`
`),n)}function no(e,t,n,r){let[i,a]=Sa(e,t,r);return n&&mi(i),[i,a]}function ro(e,t){let{commonColor:n}=fa(t);return n(e)}var{AsymmetricMatcher:io,DOMCollection:ao,DOMElement:oo,Immutable:so,ReactElement:co,ReactTestComponent:lo}=gr,uo=[lo,co,oo,ao,so,io,gr.Error],fo={maxDepth:20,plugins:uo},po={callToJSON:!1,maxDepth:8,plugins:uo},mo=(e,t)=>t;function ho(e,t,n,r=mo){if(Object.is(e,t))return``;let i=ba(e),a=i,o=!1;if(i===`object`&&typeof e.asymmetricMatch==`function`){if(e.$$typeof!==Symbol.for(`jest.asymmetricMatcher`)||typeof e.getExpectedType!=`function`)return;a=e.getExpectedType(),o=a===`string`}if(a!==ba(t)){let{aAnnotation:i,aColor:a,aIndicator:o,bAnnotation:s,bColor:c,bIndicator:l}=fa(n),u=bo(po,n),d=hr(e,u),f=hr(t,u),p=1e5;function m(e){return e.length<=p?e:`${e.slice(0,p)}...`}return d=r(`expected`,m(d)),f=r(`actual`,m(f)),`${a(`${o} ${i}:`)}
${d}

${c(`${l} ${s}:`)}
${f}`}if(!o)switch(i){case`string`:return _a(e.split(`
`),t.split(`
`),n);case`boolean`:case`number`:return go(e,t,n,r);case`map`:return yo(_o(e),_o(t),n,r);case`set`:return yo(vo(e),vo(t),n,r);default:return yo(e,t,n,r)}}function go(e,t,n,r=mo){let i=r(`expected`,hr(e,fo)),a=r(`actual`,hr(t,fo));return i===a?``:_a(i.split(`
`),a.split(`
`),n)}function _o(e){return new Map(Array.from(e.entries()).sort())}function vo(e){return new Set(Array.from(e.values()).sort())}function yo(e,t,n,r=mo){let i,a=!1;try{i=xo(e,t,bo(fo,n),n,r)}catch{a=!0}let o=ro(Ci,n);return i!==void 0&&i!==o||(i=xo(e,t,bo(po,n),n,r))===o||a||(i=`${ro(wi,n)}

${i}`),i}function bo(e,t){let{compareKeys:n,printBasicPrototype:r,maxDepth:i}=fa(t);return{...e,compareKeys:n,printBasicPrototype:r,maxDepth:i??e.maxDepth}}function xo(e,t,n,r,i=mo){let a={...n,indent:0},o=hr(e,a),s=hr(t,a);if(o===s)return ro(Ci,r);{let a=i(`expected`,hr(e,n)),c=i(`actual`,hr(t,n));return va(a.split(`
`),c.split(`
`),o.split(`
`),s.split(`
`),r)}}var So=2e4;function Co(e){return ri(e)===`Object`&&typeof e.asymmetricMatch==`function`}function wo(e,t){let n=ri(e);return n===ri(t)&&(n===`Object`||n===`Array`)}function To(e,t,n,r){let{aAnnotation:i,bAnnotation:a}=fa(n);if(typeof t==`string`&&typeof e==`string`&&t.length>0&&e.length>0&&t.length<=So&&e.length<=So&&t!==e){if(t.includes(`
`)||e.includes(`
`))return to(t,e,n);let[r]=no(t,e,!0),o=r.some(e=>e[0]===0),s=is(i,a);return`${s(i)+function(e){return _.green(os(wr(e)))}(ss(r,-1,o))}
${s(a)+function(e){return _.red(os(wr(e)))}(ss(r,1,o))}`}let o=oi(t,{forceWritable:!0}),{replacedExpected:s,replacedActual:c}=Eo(oi(e,{forceWritable:!0}),o);return ho(s,c,n,r?function(e){return(t,n)=>(e[t]=n,n)}(r):mo)}function Eo(e,t,n=new WeakSet,r=new WeakSet){if(e instanceof Error&&t instanceof Error&&e.cause!==void 0&&t.cause===void 0)return delete e.cause,{replacedActual:e,replacedExpected:t};if(Co(t)){let i=ts(t,e);return i===void 0?{replacedActual:e,replacedExpected:t}:Eo(e,i,n,r)}if(Co(e)){let i=ts(e,t);return i===void 0?{replacedActual:e,replacedExpected:t}:Eo(i,t,n,r)}return e===t||!wo(e,t)||n.has(e)||r.has(t)||(n.add(e),r.add(t),ii(t).forEach(i=>{let a=t[i],o=e[i];if(Co(a)){if(a.asymmetricMatch(o)){t[i]=o;return}}else if(Co(o)){if(o.asymmetricMatch(a)){e[i]=a;return}}else if(!wo(o,a))return;let s=Eo(o,a,n,r);s.replacedActual!==o&&(e[i]=s.replacedActual),s.replacedExpected!==a&&(t[i]=s.replacedExpected)})),{replacedActual:e,replacedExpected:t}}function es(e){if(!Co(e))return!1;let t=e.toString();return t===`ObjectContaining`||t===`ArrayContaining`}function ts(e,t){if(!es(e)||e.asymmetricMatch(t))return;let n=e.sample;if(e.toString()===`ArrayContaining`)return Array.isArray(n)&&Array.isArray(t)?ns(e,n,t):void 0;if(ri(n)===`Object`&&ri(t)===`Object`){let e=Object.create(Object.getPrototypeOf(t),Object.getOwnPropertyDescriptors(t));return Object.defineProperties(e,Object.getOwnPropertyDescriptors(n))}}function ns(e,t,n){let r=(t,n)=>Object.create(e,{sample:{value:[n]}}).asymmetricMatch(t),i=[],a=[];for(let e of t)r(n,e)?i.push(e):a.push(e);let o=n.map((e,t)=>t).filter(e=>!r(i,n[e])),s=[...n];for(let e of a){let t=o.findIndex(t=>rs(e,n[t]));t===-1?s.push(e):s[o.splice(t,1)[0]]=e}return s}function rs(e,t){return Co(e)?es(e)&&wo(t,e.sample):wo(t,e)}function is(...e){let t=e.reduce((e,t)=>t.length>e?t.length:e,0);return e=>`${e}: ${` `.repeat(t-e.length)}`}var as=`·`;function os(e){return e.replace(/\s+$/gm,e=>as.repeat(e.length))}function ss(e,t,n){return e.reduce((e,r)=>e+(r[0]===0?r[1]:r[0]===t?n?_.inverse(r[1]):r[1]:``),``)}var{bind:cs,call:ls}=Function.prototype,us=cs.bind(ls),ds=globalThis.WeakRef;us(Array.prototype.at),us(Array.prototype.push),us(Array.prototype.shift),us(Set.prototype.add),us(Set.prototype.clear);var fs=us(Set.prototype.delete);us(Set.prototype.has),us(WeakMap.prototype.get),us(WeakMap.prototype.set),us(ds.prototype.deref),us(FinalizationRegistry.prototype.register),us(String.prototype.includes);function ps(e){return typeof e==`function`&&`_isMockFunction`in e&&e._isMockFunction===!0}var ms=new Set,hs=new Set;new FinalizationRegistry(e=>{fs(ms,e),fs(hs,e)});var gs=`@@__IMMUTABLE_RECORD__@@`,_s=`@@__IMMUTABLE_ITERABLE__@@`,vs=Object.getPrototypeOf({});function ys(e){return e instanceof Error?`<unserializable>: ${e.message}`:typeof e==`string`?`<unserializable>: ${e}`:`<unserializable>`}function bs(e,t=new WeakMap){if(!e||typeof e==`string`)return e;if(e instanceof Error&&`toJSON`in e&&typeof e.toJSON==`function`){let n=e.toJSON();return n&&n!==e&&typeof n==`object`&&(typeof e.message==`string`&&xs(()=>n.message??=Ss(e.message)),typeof e.stack==`string`&&xs(()=>n.stack??=e.stack),typeof e.name==`string`&&xs(()=>n.name??=e.name),e.cause!=null&&xs(()=>n.cause??=bs(e.cause,t))),bs(n,t)}if(typeof e==`function`)return`Function<${e.name||`anonymous`}>`;if(typeof e==`symbol`)return e.toString();if(typeof e!=`object`)return e;if(typeof Buffer<`u`&&e instanceof Buffer)return`<Buffer(${e.length}) ...>`;if(typeof Uint8Array<`u`&&e instanceof Uint8Array)return`<Uint8Array(${e.length}) ...>`;if(e&&(e[_s]||e[gs]))return bs(e.toJSON(),t);if(e instanceof Promise||e.constructor&&e.constructor.prototype===`AsyncFunction`)return`Promise`;if(typeof Element<`u`&&e instanceof Element)return e.tagName;if(typeof e.toJSON==`function`)return bs(e.toJSON(),t);if(t.has(e))return t.get(e);if(Array.isArray(e)){let n=Array(e.length);return t.set(e,n),e.forEach((e,r)=>{try{n[r]=bs(e,t)}catch(e){n[r]=ys(e)}}),n}{let n=Object.create(null);t.set(e,n);let r=e;for(;r&&r!==vs;)Object.getOwnPropertyNames(r).forEach(r=>{if(!(r in n))try{n[r]=bs(e[r],t)}catch(e){delete n[r],n[r]=ys(e)}}),r=Object.getPrototypeOf(r);return e instanceof Error&&xs(()=>n.message=Ss(e.message)),n}}function xs(e){try{return e()}catch{}}function Ss(e){return e.replace(/\(0\s?,\s?__vite_ssr_import_\d+__.(\w+)\)/g,`$1`).replace(/__(vite_ssr_import|vi_import)_\d+__\./g,``).replace(/getByTestId('__vitest_\d+__')/g,`page`)}function Cs(e,t,n=new WeakSet){if(!e||typeof e!=`object`)return{message:String(e)};let r=e;if(r.showDiff||r.showDiff===void 0&&r.expected!==void 0&&r.actual!==void 0){let e={...t,...r.diffOptions};r.diff=To(r.actual,r.expected,e,r),r.expected=ws(r.expected,e),r.actual=ws(r.actual,e)}try{!n.has(r)&&typeof r.cause==`object`&&(n.add(r),r.cause=Cs(r.cause,t,n))}catch{}try{return bs(r)}catch(e){return bs(Error(`Failed to fully serialize error: ${e?.message}
Inner error message: ${r?.message}`))}}function ws(e,t){return typeof e==`string`?e:hr(e,function(e){return bo(fo,e)}(t))}var Ts=Object.defineProperty,Es=(e,t,n)=>t in e?Ts(e,t,{enumerable:!0,configurable:!0,writable:!0,value:n}):e[t]=n,b=(e,t)=>Ts(e,`name`,{value:t,configurable:!0}),ec=(e,t)=>{for(var n in t)Ts(e,n,{get:t[n],enumerable:!0})},tc=(e,t,n)=>Es(e,typeof t==`symbol`?t:t+``,n),nc={};ec(nc,{addChainableMethod:()=>ff,addLengthGuard:()=>Cd,addMethod:()=>tf,addProperty:()=>xd,checkError:()=>rc,compareByInspect:()=>mf,eql:()=>xu,events:()=>_d,expectTypes:()=>mc,flag:()=>x,getActual:()=>hc,getMessage:()=>mu,getName:()=>bf,getOperator:()=>yf,getOwnEnumerableProperties:()=>gf,getOwnEnumerablePropertySymbols:()=>hf,getPathInfo:()=>hd,hasProperty:()=>fd,inspect:()=>w,isNaN:()=>_f,isNumeric:()=>Sf,isProxyEnabled:()=>bd,isRegExp:()=>xf,objDisplay:()=>pu,overwriteChainableMethod:()=>pf,overwriteMethod:()=>rf,overwriteProperty:()=>nf,proxify:()=>Ed,test:()=>dc,transferFlags:()=>hu,type:()=>S});var rc={};ec(rc,{compatibleConstructor:()=>sc,compatibleInstance:()=>oc,compatibleMessage:()=>cc,getConstructorName:()=>lc,getMessage:()=>uc});function ic(e){return e instanceof Error||Object.prototype.toString.call(e)===`[object Error]`}b(ic,`isErrorInstance`);function ac(e){return Object.prototype.toString.call(e)===`[object RegExp]`}b(ac,`isRegExp`);function oc(e,t){return ic(t)&&e===t}b(oc,`compatibleInstance`);function sc(e,t){return ic(t)?e.constructor===t.constructor||e instanceof t.constructor:(typeof t==`object`||typeof t==`function`)&&t.prototype?e.constructor===t||e instanceof t:!1}b(sc,`compatibleConstructor`);function cc(e,t){let n=typeof e==`string`?e:e.message;return n===void 0?!1:ac(t)?t.test(n):typeof t==`string`&&n.indexOf(t)!==-1}b(cc,`compatibleMessage`);function lc(e){let t=e;return ic(e)?t=e.constructor.name:typeof e==`function`&&(t=e.name)===``&&(t=new e().name||t),t}b(lc,`getConstructorName`);function uc(e){let t=``;return e&&e.message?t=e.message:typeof e==`string`&&(t=e),t}b(uc,`getMessage`);function x(e,t,n){let r=e.__flags||=Object.create(null);if(arguments.length===3)r[t]=n;else return r[t]}b(x,`flag`);function dc(e,t){let n=x(e,`negate`),r=t[0];return n?!r:r}b(dc,`test`);function S(e){if(e===void 0)return`undefined`;if(e===null)return`null`;let t=e[Symbol.toStringTag];return typeof t==`string`?t:Object.prototype.toString.call(e).slice(8,-1)}b(S,`type`);var fc=`captureStackTrace`in Error,pc=class e extends Error{constructor(t=`Unspecified AssertionError`,n,r){super(t),tc(this,`message`),this.message=t,fc&&Error.captureStackTrace(this,r||e);for(let e in n)e in this||(this[e]=n[e])}get name(){return`AssertionError`}get ok(){return!1}toJSON(e){return{...this,name:this.name,message:this.message,ok:!1,stack:e===!1?void 0:this.stack}}};b(pc,`AssertionError`);var C=pc;function mc(e,t){let n=x(e,`message`),r=x(e,`ssfi`);n=n?n+`: `:``,e=x(e,`object`),(t=t.map(function(e){return e.toLowerCase()})).sort();let i=t.map(function(e,n){let r=~[`a`,`e`,`i`,`o`,`u`].indexOf(e.charAt(0))?`an`:`a`;return(t.length>1&&n===t.length-1?`or `:``)+r+` `+e}).join(`, `),a=S(e).toLowerCase();if(!t.some(function(e){return a===e}))throw new C(n+`object tested must be `+i+`, but `+a+` given`,void 0,r)}b(mc,`expectTypes`);function hc(e,t){return t.length>4?t[4]:e._obj}b(hc,`getActual`);var gc={bold:[`1`,`22`],dim:[`2`,`22`],italic:[`3`,`23`],underline:[`4`,`24`],inverse:[`7`,`27`],hidden:[`8`,`28`],strike:[`9`,`29`],black:[`30`,`39`],red:[`31`,`39`],green:[`32`,`39`],yellow:[`33`,`39`],blue:[`34`,`39`],magenta:[`35`,`39`],cyan:[`36`,`39`],white:[`37`,`39`],brightblack:[`30;1`,`39`],brightred:[`31;1`,`39`],brightgreen:[`32;1`,`39`],brightyellow:[`33;1`,`39`],brightblue:[`34;1`,`39`],brightmagenta:[`35;1`,`39`],brightcyan:[`36;1`,`39`],brightwhite:[`37;1`,`39`],grey:[`90`,`39`]},_c={special:`cyan`,number:`yellow`,bigint:`yellow`,boolean:`yellow`,undefined:`grey`,null:`bold`,string:`green`,symbol:`green`,date:`magenta`,regexp:`red`},vc=`…`;function yc(e,t){let n=gc[_c[t]]||gc[t]||``;return n?`[${n[0]}m${String(e)}[${n[1]}m`:String(e)}b(yc,`colorise`);function bc({showHidden:e=!1,depth:t=2,colors:n=!1,customInspect:r=!0,showProxy:i=!1,maxArrayLength:a=1/0,breakLength:o=1/0,seen:s=[],truncate:c=1/0,stylize:l=String}={},u){let d={showHidden:!!e,depth:Number(t),colors:!!n,customInspect:!!r,showProxy:!!i,maxArrayLength:Number(a),breakLength:Number(o),truncate:Number(c),seen:s,inspect:u,stylize:l};return d.colors&&(d.stylize=yc),d}b(bc,`normaliseOptions`);function xc(e){return e>=`\ud800`&&e<=`\udbff`}b(xc,`isHighSurrogate`);function Sc(e,t,n=vc){e=String(e);let r=n.length,i=e.length;if(r>t&&i>r)return n;if(i>t&&i>r){let i=t-r;return i>0&&xc(e[i-1])&&--i,`${e.slice(0,i)}${n}`}return e}b(Sc,`truncate`);function Cc(e,t,n,r=`, `){n||=t.inspect;let i=e.length;if(i===0)return``;let a=t.truncate,o=``,s=``,c=``;for(let l=0;l<i;l+=1){let i=l+1===e.length,u=l+2===e.length;c=`${vc}(${e.length-l})`;let d=e[l];t.truncate=a-o.length-(i?0:r.length);let f=s||n(d,t)+(i?``:r),p=o.length+f.length,m=p+c.length;if(i&&p>a&&o.length+c.length<=a||!i&&!u&&m>a||(s=i?``:n(e[l+1],t)+(u?``:r),!i&&u&&m>a&&p+s.length>a))break;if(o+=f,!i&&!u&&p+s.length>=a){c=`${vc}(${e.length-l-1})`;break}c=``}return`${o}${c}`}b(Cc,`inspectList`);function wc(e){return e.match(/^[a-zA-Z_][a-zA-Z_0-9]*$/)?e:JSON.stringify(e).replace(/'/g,`\\'`).replace(/\\"/g,`"`).replace(/(^"|"$)/g,`'`)}b(wc,`quoteComplexKey`);function Tc([e,t],n){return n.truncate-=2,typeof e==`string`?e=wc(e):typeof e!=`number`&&(e=`[${n.inspect(e,n)}]`),n.truncate-=e.length,t=n.inspect(t,n),`${e}: ${t}`}b(Tc,`inspectProperty`);function Ec(e,t){let n=Object.keys(e).slice(e.length);if(!e.length&&!n.length)return`[]`;t.truncate-=4;let r=Cc(e,t);t.truncate-=r.length;let i=``;return n.length&&(i=Cc(n.map(t=>[t,e[t]]),t,Tc)),`[ ${r}${i?`, ${i}`:``} ]`}b(Ec,`inspectArray`);var el=b(e=>typeof Buffer==`function`&&e instanceof Buffer?`Buffer`:e[Symbol.toStringTag]?e[Symbol.toStringTag]:e.constructor.name,`getArrayName`);function tl(e,t){let n=el(e);t.truncate-=n.length+4;let r=Object.keys(e).slice(e.length);if(!e.length&&!r.length)return`${n}[]`;let i=``;for(let n=0;n<e.length;n++){let r=`${t.stylize(Sc(e[n],t.truncate),`number`)}${n===e.length-1?``:`, `}`;if(t.truncate-=r.length,e[n]!==e.length&&t.truncate<=3){i+=`${vc}(${e.length-e[n]+1})`;break}i+=r}let a=``;return r.length&&(a=Cc(r.map(t=>[t,e[t]]),t,Tc)),`${n}[ ${i}${a?`, ${a}`:``} ]`}b(tl,`inspectTypedArray`);function nl(e,t){let n=e.toJSON();if(n===null)return`Invalid Date`;let r=n.split(`T`),i=r[0];return t.stylize(`${i}T${Sc(r[1],t.truncate-i.length-1)}`,`date`)}b(nl,`inspectDate`);function rl(e,t){let n=e[Symbol.toStringTag]||`Function`,r=e.name;return r?t.stylize(`[${n} ${Sc(r,t.truncate-11)}]`,`special`):t.stylize(`[${n}]`,`special`)}b(rl,`inspectFunction`);function il([e,t],n){return n.truncate-=4,e=n.inspect(e,n),n.truncate-=e.length,t=n.inspect(t,n),`${e} => ${t}`}b(il,`inspectMapEntry`);function al(e){let t=[];return e.forEach((e,n)=>{t.push([n,e])}),t}b(al,`mapToEntries`);function ol(e,t){return e.size===0?`Map{}`:(t.truncate-=7,`Map{ ${Cc(al(e),t,il)} }`)}b(ol,`inspectMap`);var sl=Number.isNaN||(e=>e!==e);function cl(e,t){return sl(e)?t.stylize(`NaN`,`number`):e===1/0?t.stylize(`Infinity`,`number`):e===-1/0?t.stylize(`-Infinity`,`number`):e===0?t.stylize(1/e==1/0?`+0`:`-0`,`number`):t.stylize(Sc(String(e),t.truncate),`number`)}b(cl,`inspectNumber`);function ll(e,t){let n=Sc(e.toString(),t.truncate-1);return n!==vc&&(n+=`n`),t.stylize(n,`bigint`)}b(ll,`inspectBigInt`);function ul(e,t){let n=e.toString().split(`/`)[2],r=t.truncate-(2+n.length),i=e.source;return t.stylize(`/${Sc(i,r)}/${n}`,`regexp`)}b(ul,`inspectRegExp`);function dl(e){let t=[];return e.forEach(e=>{t.push(e)}),t}b(dl,`arrayFromSet`);function fl(e,t){return e.size===0?`Set{}`:(t.truncate-=7,`Set{ ${Cc(dl(e),t)} }`)}b(fl,`inspectSet`);var pl=RegExp(`['\\u0000-\\u001f\\u007f-\\u009f\\u00ad\\u0600-\\u0604\\u070f\\u17b4\\u17b5\\u200c-\\u200f\\u2028-\\u202f\\u2060-\\u206f\\ufeff\\ufff0-\\uffff]`,`g`),ml={"\b":`\\b`,"	":`\\t`,"\n":`\\n`,"\f":`\\f`,"\r":`\\r`,"'":`\\'`,"\\":`\\\\`},hl=16,gl=4;function _l(e){return ml[e]||`\\u${`0000${e.charCodeAt(0).toString(hl)}`.slice(-gl)}`}b(_l,`escape`);function vl(e,t){return pl.test(e)&&(e=e.replace(pl,_l)),t.stylize(`'${Sc(e,t.truncate-2)}'`,`string`)}b(vl,`inspectString`);function yl(e){return`description`in Symbol.prototype?e.description?`Symbol(${e.description})`:`Symbol()`:e.toString()}b(yl,`inspectSymbol`);var bl=b(()=>`Promise{…}`,`getPromiseValue`);function xl(e,t){let n=Object.getOwnPropertyNames(e),r=Object.getOwnPropertySymbols?Object.getOwnPropertySymbols(e):[];if(n.length===0&&r.length===0)return`{}`;if(t.truncate-=4,t.seen=t.seen||[],t.seen.includes(e))return`[Circular]`;t.seen.push(e);let i=Cc(n.map(t=>[t,e[t]]),t,Tc),a=Cc(r.map(t=>[t,e[t]]),t,Tc);t.seen.pop();let o=``;return i&&a&&(o=`, `),`{ ${i}${o}${a} }`}b(xl,`inspectObject`);var Sl=typeof Symbol<`u`&&Symbol.toStringTag?Symbol.toStringTag:!1;function Cl(e,t){let n=``;return Sl&&Sl in e&&(n=e[Sl]),(n||=e.constructor.name)&&n!==`_class`||(n=`<Anonymous Class>`),t.truncate-=n.length,`${n}${xl(e,t)}`}b(Cl,`inspectClass`);function wl(e,t){return e.length===0?`Arguments[]`:(t.truncate-=13,`Arguments[ ${Cc(e,t)} ]`)}b(wl,`inspectArguments`);var Tl=[`stack`,`line`,`column`,`name`,`message`,`fileName`,`lineNumber`,`columnNumber`,`number`,`description`,`cause`];function El(e,t){let n=Object.getOwnPropertyNames(e).filter(e=>Tl.indexOf(e)===-1),r=e.name;t.truncate-=r.length;let i=``;if(typeof e.message==`string`?i=Sc(e.message,t.truncate):n.unshift(`message`),i=i?`: ${i}`:``,t.truncate-=i.length+5,t.seen=t.seen||[],t.seen.includes(e))return`[Circular]`;t.seen.push(e);let a=Cc(n.map(t=>[t,e[t]]),t,Tc);return`${r}${i}${a?` { ${a} }`:``}`}b(El,`inspectObject`);function eu([e,t],n){return n.truncate-=3,t?`${n.stylize(String(e),`yellow`)}=${n.stylize(`"${t}"`,`string`)}`:`${n.stylize(String(e),`yellow`)}`}b(eu,`inspectAttribute`);function tu(e,t){return Cc(e,t,nu,`
`)}b(tu,`inspectNodeCollection`);function nu(e,t){switch(e.nodeType){case 1:return ru(e,t);case 3:return t.inspect(e.data,t);default:return t.inspect(e,t)}}b(nu,`inspectNode`);function ru(e,t){let n=e.getAttributeNames(),r=e.tagName.toLowerCase(),i=t.stylize(`<${r}`,`special`),a=t.stylize(`>`,`special`),o=t.stylize(`</${r}>`,`special`);t.truncate-=r.length*2+5;let s=``;n.length>0&&(s+=` `,s+=Cc(n.map(t=>[t,e.getAttribute(t)]),t,eu,` `)),t.truncate-=s.length;let c=t.truncate,l=tu(e.children,t);return l&&l.length>c&&(l=`${vc}(${e.children.length})`),`${i}${s}${a}${l}${o}`}b(ru,`inspectHTML`);var iu=typeof Symbol==`function`&&typeof Symbol.for==`function`?Symbol.for(`chai/inspect`):`@@chai/inspect`,au=Symbol.for(`nodejs.util.inspect.custom`),ou=new WeakMap,su={},cu={undefined:b((e,t)=>t.stylize(`undefined`,`undefined`),`undefined`),null:b((e,t)=>t.stylize(`null`,`null`),`null`),boolean:b((e,t)=>t.stylize(String(e),`boolean`),`boolean`),Boolean:b((e,t)=>t.stylize(String(e),`boolean`),`Boolean`),number:cl,Number:cl,bigint:ll,BigInt:ll,string:vl,String:vl,function:rl,Function:rl,symbol:yl,Symbol:yl,Array:Ec,Date:nl,Map:ol,Set:fl,RegExp:ul,Promise:bl,WeakSet:b((e,t)=>t.stylize(`WeakSet{…}`,`special`),`WeakSet`),WeakMap:b((e,t)=>t.stylize(`WeakMap{…}`,`special`),`WeakMap`),Arguments:wl,Int8Array:tl,Uint8Array:tl,Uint8ClampedArray:tl,Int16Array:tl,Uint16Array:tl,Int32Array:tl,Uint32Array:tl,Float32Array:tl,Float64Array:tl,Generator:b(()=>``,`Generator`),DataView:b(()=>``,`DataView`),ArrayBuffer:b(()=>``,`ArrayBuffer`),Error:El,HTMLCollection:tu,NodeList:tu},lu=b((e,t,n,r)=>iu in e&&typeof e[iu]==`function`?e[iu](t):au in e&&typeof e[au]==`function`?e[au](t.depth,t,r):`inspect`in e&&typeof e.inspect==`function`?e.inspect(t.depth,t):`constructor`in e&&ou.has(e.constructor)?ou.get(e.constructor)(e,t):su[n]?su[n](e,t):``,`inspectCustom`),uu=Object.prototype.toString;function du(e,t={}){let n=bc(t,du),{customInspect:r}=n,i=e===null?`null`:typeof e;if(i===`object`&&(i=uu.call(e).slice(8,-1)),i in cu)return cu[i](e,n);if(r&&e){let t=lu(e,n,i,du);if(t)return typeof t==`string`?t:du(t,n)}let a=e?Object.getPrototypeOf(e):!1;return a===Object.prototype||a===null?xl(e,n):e&&typeof HTMLElement==`function`&&e instanceof HTMLElement?ru(e,n):`constructor`in e?e.constructor===Object?xl(e,n):Cl(e,n):e===Object(e)?xl(e,n):n.stylize(String(e),i)}b(du,`inspect`);var fu={includeStack:!1,showDiff:!0,truncateThreshold:40,useProxy:!0,proxyExcludedKeys:[`then`,`catch`,`inspect`,`toJSON`],deepEqual:null};function w(e,t,n,r){return du(e,{colors:r,depth:n===void 0?2:n,showHidden:t,truncate:fu.truncateThreshold?fu.truncateThreshold:1/0})}b(w,`inspect`);function pu(e){let t=w(e),n=Object.prototype.toString.call(e);if(fu.truncateThreshold&&t.length>=fu.truncateThreshold){if(n===`[object Function]`){let t=e;return!t.name||t.name===``?`[Function]`:`[Function: `+t.name+`]`}if(n===`[object Array]`)return`[ Array(`+e.length+`) ]`;if(n===`[object Object]`){let t=Object.keys(e);return`{ Object (`+(t.length>2?t.splice(0,2).join(`, `)+`, ...`:t.join(`, `))+`) }`}return t}return t}b(pu,`objDisplay`);function mu(e,t){let n=x(e,`negate`),r=x(e,`object`),i=t[3],a=hc(e,t),o=n?t[2]:t[1],s=x(e,`message`);typeof o==`function`&&(o=o());let c=(o||``).replace(/#\{(this|act|exp)\}/g,function(e,t){return pu(t===`this`?r:t===`act`?a:i)});return s?s+`: `+c:c}b(mu,`getMessage`);function hu(e,t,n){let r=e,i=t,a=r.__flags||=Object.create(null),o=i.__flags||=Object.create(null);n=arguments.length!==3||n;for(let e in a)(n||e!==`object`&&e!==`ssfi`&&e!==`lockSsfi`&&e!=`message`)&&(o[e]=a[e])}b(hu,`transferFlags`);function gu(e){if(e===void 0)return`undefined`;if(e===null)return`null`;let t=e[Symbol.toStringTag];return typeof t==`string`?t:Object.prototype.toString.call(e).slice(8,-1)}b(gu,`type`);function _u(){this._key=`chai/deep-eql__`+Math.random()+Date.now()}b(_u,`FakeMap`),_u.prototype={get:b(function(e){return e[this._key]},`get`),set:b(function(e,t){Object.isExtensible(e)&&Object.defineProperty(e,this._key,{value:t,configurable:!0})},`set`)};var vu=typeof WeakMap==`function`?WeakMap:_u;function yu(e,t,n){if(!n||ud(e)||ud(t))return null;var r=n.get(e);if(r){var i=r.get(t);if(typeof i==`boolean`)return i}return null}b(yu,`memoizeCompare`);function bu(e,t,n,r){if(!(!n||ud(e)||ud(t))){var i=n.get(e);i?i.set(t,r):((i=new vu).set(t,r),n.set(e,i))}}b(bu,`memoizeSet`);var xu=Su;function Su(e,t,n){if(n&&n.comparator)return wu(e,t,n);var r=Cu(e,t);return r===null?wu(e,t,n):r}b(Su,`deepEqual`);function Cu(e,t){return e===t?e!==0||1/e==1/t:e!==e&&t!==t?!0:ud(e)||ud(t)?!1:null}b(Cu,`simpleEqual`);function wu(e,t,n){n||={},n.memoize=n.memoize===!1?!1:n.memoize||new vu;var r=n&&n.comparator,i=yu(e,t,n.memoize);if(i!==null)return i;var a=yu(t,e,n.memoize);if(a!==null)return a;if(r){var o=r(e,t);if(o===!1||o===!0)return bu(e,t,n.memoize,o),o;var s=Cu(e,t);if(s!==null)return s}var c=gu(e);if(c!==gu(t))return bu(e,t,n.memoize,!1),!1;bu(e,t,n.memoize,!0);var l=Tu(e,t,c,n);return bu(e,t,n.memoize,l),l}b(wu,`extensiveDeepEqual`);function Tu(e,t,n,r){switch(n){case`String`:case`Number`:case`Boolean`:case`Date`:return Su(e.valueOf(),t.valueOf());case`Promise`:case`Symbol`:case`function`:case`WeakMap`:case`WeakSet`:return e===t;case`Error`:return cd(e,t,[`name`,`message`,`code`],r);case`Arguments`:case`Int8Array`:case`Uint8Array`:case`Uint8ClampedArray`:case`Int16Array`:case`Uint16Array`:case`Int32Array`:case`Uint32Array`:case`Float32Array`:case`Float64Array`:case`Array`:return td(e,t,r);case`RegExp`:return Eu(e,t);case`Generator`:return nd(e,t,r);case`DataView`:return td(new Uint8Array(e.buffer),new Uint8Array(t.buffer),r);case`ArrayBuffer`:return td(new Uint8Array(e),new Uint8Array(t),r);case`Set`:case`Map`:return ed(e,t,r);case`Temporal.PlainDate`:case`Temporal.PlainTime`:case`Temporal.PlainDateTime`:case`Temporal.Instant`:case`Temporal.ZonedDateTime`:case`Temporal.PlainYearMonth`:case`Temporal.PlainMonthDay`:return e.equals(t);case`Temporal.Duration`:return e.total(`nanoseconds`)===t.total(`nanoseconds`);case`Temporal.TimeZone`:case`Temporal.Calendar`:return e.toString()===t.toString();default:return ld(e,t,r)}}b(Tu,`extensiveDeepEqualByType`);function Eu(e,t){return e.toString()===t.toString()}b(Eu,`regexpEqual`);function ed(e,t,n){try{if(e.size!==t.size)return!1;if(e.size===0)return!0}catch{return!1}var r=[],i=[];return e.forEach(b(function(e,t){r.push([e,t])},`gatherEntries`)),t.forEach(b(function(e,t){i.push([e,t])},`gatherEntries`)),td(r.sort(),i.sort(),n)}b(ed,`entriesEqual`);function td(e,t,n){var r=e.length;if(r!==t.length)return!1;if(r===0)return!0;for(var i=-1;++i<r;)if(Su(e[i],t[i],n)===!1)return!1;return!0}b(td,`iterableEqual`);function nd(e,t,n){return td(ad(e),ad(t),n)}b(nd,`generatorEqual`);function rd(e){return typeof Symbol<`u`&&typeof e==`object`&&Symbol.iterator!==void 0&&typeof e[Symbol.iterator]==`function`}b(rd,`hasIteratorFunction`);function id(e){if(rd(e))try{return ad(e[Symbol.iterator]())}catch{return[]}return[]}b(id,`getIteratorEntries`);function ad(e){for(var t=e.next(),n=[t.value];t.done===!1;)t=e.next(),n.push(t.value);return n}b(ad,`getGeneratorEntries`);function od(e){var t=[];for(var n in e)t.push(n);return t}b(od,`getEnumerableKeys`);function sd(e){for(var t=[],n=Object.getOwnPropertySymbols(e),r=0;r<n.length;r+=1){var i=n[r];Object.getOwnPropertyDescriptor(e,i).enumerable&&t.push(i)}return t}b(sd,`getEnumerableSymbols`);function cd(e,t,n,r){var i=n.length;if(i===0)return!0;for(var a=0;a<i;a+=1)if(Su(e[n[a]],t[n[a]],r)===!1)return!1;return!0}b(cd,`keysEqual`);function ld(e,t,n){var r=od(e),i=od(t),a=sd(e),o=sd(t);if(r=r.concat(a),i=i.concat(o),r.length&&r.length===i.length)return td(dd(r).sort(),dd(i).sort())!==!1&&cd(e,t,r,n);var s=id(e),c=id(t);return s.length&&s.length===c.length?(s.sort(),c.sort(),td(s,c,n)):r.length===0&&s.length===0&&i.length===0&&c.length===0}b(ld,`objectEqual`);function ud(e){return typeof e!=`object`||!e}b(ud,`isPrimitive`);function dd(e){return e.map(b(function(e){return typeof e==`symbol`?e.toString():e},`mapSymbol`))}b(dd,`mapSymbols`);function fd(e,t){return e!=null&&t in Object(e)}b(fd,`hasProperty`);function pd(e){return e.replace(/([^\\])\[/g,`$1.[`).match(/(\\\.|[^.]+?)+/g).map(e=>{if(e===`constructor`||e===`__proto__`||e===`prototype`)return{};let t=/^\[(\d+)\]$/.exec(e);return t?{i:parseFloat(t[1])}:{p:e.replace(/\\([.[\]])/g,`$1`)}})}b(pd,`parsePath`);function md(e,t,n){let r=e,i=null;n=n===void 0?t.length:n;for(let e=0;e<n;e++){let a=t[e];r&&(r=a.p===void 0?r[a.i]:r[a.p],e===n-1&&(i=r))}return i}b(md,`internalGetPathValue`);function hd(e,t){let n=pd(t),r=n[n.length-1],i={parent:n.length>1?md(e,n,n.length-1):e,name:r.p||r.i,value:md(e,n)};return i.exists=fd(i.parent,i.name),i}b(hd,`getPathInfo`);var gd=class e{constructor(t,n,r,i){return tc(this,`__flags`,{}),x(this,`ssfi`,r||e),x(this,`lockSsfi`,i),x(this,`object`,t),x(this,`message`,n),x(this,`eql`,fu.deepEqual||xu),Ed(this)}static get includeStack(){return console.warn(`Assertion.includeStack is deprecated, use chai.config.includeStack instead.`),fu.includeStack}static set includeStack(e){console.warn(`Assertion.includeStack is deprecated, use chai.config.includeStack instead.`),fu.includeStack=e}static get showDiff(){return console.warn(`Assertion.showDiff is deprecated, use chai.config.showDiff instead.`),fu.showDiff}static set showDiff(e){console.warn(`Assertion.showDiff is deprecated, use chai.config.showDiff instead.`),fu.showDiff=e}static addProperty(e,t){xd(this.prototype,e,t)}static addMethod(e,t){tf(this.prototype,e,t)}static addChainableMethod(e,t,n){ff(this.prototype,e,t,n)}static overwriteProperty(e,t){nf(this.prototype,e,t)}static overwriteMethod(e,t){rf(this.prototype,e,t)}static overwriteChainableMethod(e,t,n){pf(this.prototype,e,t,n)}assert(e,t,n,r,i,a){let o=dc(this,arguments);if(!1!==a&&(a=!0),r===void 0&&i===void 0&&(a=!1),!0!==fu.showDiff&&(a=!1),!o){t=mu(this,arguments);let e={actual:hc(this,arguments),expected:r,showDiff:a},n=yf(this,arguments);throw n&&(e.operator=n),new C(t,e,fu.includeStack?this.assert:x(this,`ssfi`))}}get _obj(){return x(this,`object`)}set _obj(e){x(this,`object`,e)}};b(gd,`Assertion`);var T=gd,_d=new EventTarget,vd=class extends Event{constructor(e,t,n){super(e),this.name=String(t),this.fn=n}};b(vd,`PluginEvent`);var yd=vd;function bd(){return fu.useProxy&&typeof Proxy<`u`&&typeof Reflect<`u`}b(bd,`isProxyEnabled`);function xd(e,t,n){n=n===void 0?function(){}:n,Object.defineProperty(e,t,{get:b(function e(){!bd()&&!x(this,`lockSsfi`)&&x(this,`ssfi`,e);let t=n.call(this);if(t!==void 0)return t;let r=new T;return hu(this,r),r},`propertyGetter`),configurable:!0}),_d.dispatchEvent(new yd(`addProperty`,t,n))}b(xd,`addProperty`);var Sd=Object.getOwnPropertyDescriptor(function(){},`length`);function Cd(e,t,n){return Sd?.configurable&&Object.defineProperty(e,"length",{get:b(function(){throw Error(n?`Invalid Chai property: `+t+`.length. Due to a compatibility issue, "length" cannot directly follow "`+t+`". Use "`+t+`.lengthOf" instead.`:`Invalid Chai property: `+t+`.length. See docs for proper usage of "`+t+`".`)},`get`)}),e}b(Cd,`addLengthGuard`);function wd(e){let t=Object.getOwnPropertyNames(e);function n(e){t.indexOf(e)===-1&&t.push(e)}b(n,`addProperty`);let r=Object.getPrototypeOf(e);for(;r!==null;)Object.getOwnPropertyNames(r).forEach(n),r=Object.getPrototypeOf(r);return t}b(wd,`getProperties`);var Td=[`__flags`,`__methods`,`_obj`,`assert`];function Ed(e,t){return bd()?new Proxy(e,{get:b(function e(n,r){if(typeof r==`string`&&fu.proxyExcludedKeys.indexOf(r)===-1&&!Reflect.has(n,r)){if(t)throw Error(`Invalid Chai property: `+String(t)+`.`+r+`. See docs for proper usage of "`+String(t)+`".`);let e=null,i=4;throw wd(n).forEach(function(t){if(!Object.prototype.hasOwnProperty(t)&&Td.indexOf(t)===-1){let n=ef(r,t,i);n<i&&(e=t,i=n)}}),Error(e===null?`Invalid Chai property: `+r:`Invalid Chai property: `+r+`. Did you mean "`+e+`"?`)}return Td.indexOf(r)===-1&&!x(n,`lockSsfi`)&&x(n,`ssfi`,e),Reflect.get(n,r)},`proxyGetter`)}):e}b(Ed,`proxify`);function ef(e,t,n){if(Math.abs(e.length-t.length)>=n)return n;let r=[];for(let n=0;n<=e.length;n++)r[n]=Array(t.length+1).fill(0),r[n][0]=n;for(let e=0;e<t.length;e++)r[0][e]=e;for(let i=1;i<=e.length;i++){let a=e.charCodeAt(i-1);for(let e=1;e<=t.length;e++)Math.abs(i-e)>=n?r[i][e]=n:r[i][e]=Math.min(r[i-1][e]+1,r[i][e-1]+1,r[i-1][e-1]+(a===t.charCodeAt(e-1)?0:1))}return r[e.length][t.length]}b(ef,`stringDistanceCapped`);function tf(e,t,n){let r=b(function(){x(this,`lockSsfi`)||x(this,`ssfi`,r);let e=n.apply(this,arguments);if(e!==void 0)return e;let t=new T;return hu(this,t),t},`methodWrapper`);Cd(r,t,!1),e[t]=Ed(r,t),_d.dispatchEvent(new yd(`addMethod`,t,n))}b(tf,`addMethod`);function nf(e,t,n){let r=Object.getOwnPropertyDescriptor(e,t),i=b(function(){},`_super`);r&&typeof r.get==`function`&&(i=r.get),Object.defineProperty(e,t,{get:b(function e(){!bd()&&!x(this,`lockSsfi`)&&x(this,`ssfi`,e);let t=x(this,`lockSsfi`);x(this,`lockSsfi`,!0);let r=n(i).call(this);if(x(this,`lockSsfi`,t),r!==void 0)return r;let a=new T;return hu(this,a),a},`overwritingPropertyGetter`),configurable:!0})}b(nf,`overwriteProperty`);function rf(e,t,n){let r=e[t],i=b(function(){throw Error(String(t)+` is not a function`)},`_super`);r&&typeof r==`function`&&(i=r);function a(){x(this,`lockSsfi`)||x(this,`ssfi`,a);let e=x(this,`lockSsfi`);x(this,`lockSsfi`,!0);let t=n(i).apply(this,arguments);if(x(this,`lockSsfi`,e),t!==void 0)return t;let r=new T;return hu(this,r),r}b(a,`overwritingMethodWrapper`),Cd(a,String(t),!1),e[t]=Ed(a,t)}b(rf,`overwriteMethod`);var af=typeof Object.setPrototypeOf==`function`,of=b(function(){},`testFn`),sf=Object.getOwnPropertyNames(of).filter(function(e){let t=Object.getOwnPropertyDescriptor(of,e);return typeof t!=`object`||!t.configurable}),cf=Function.prototype.call,lf=Function.prototype.apply,uf=class extends yd{constructor(e,t,n,r){super(e,t,n),this.chainingBehavior=r}};b(uf,`PluginAddChainableMethodEvent`);var df=uf;function ff(e,t,n,r){let i=e;typeof r!=`function`&&(r=b(function(){},`chainingBehavior`));let a={method:n,chainingBehavior:r};i.__methods||={},i.__methods[t]=a,Object.defineProperty(e,t,{get:b(function(){a.chainingBehavior.call(this);function n(...e){x(this,`lockSsfi`)||x(this,`ssfi`,n);let t=a.method.apply(this,e);if(t!==void 0)return t;let r=new T;return hu(this,r),r}if(b(n,`chainableMethodWrapper`),Cd(n,t,!0),af){let e=Object.create(this);e.call=cf,e.apply=lf,Object.setPrototypeOf(n,e)}else Object.getOwnPropertyNames(e).forEach(function(t){if(sf.indexOf(t)!==-1)return;let r=Object.getOwnPropertyDescriptor(e,t);r&&Object.defineProperty(n,t,r)});return hu(this,n),Ed(n)},`chainableMethodGetter`),configurable:!0}),_d.dispatchEvent(new df(`addChainableMethod`,t,n,r))}b(ff,`addChainableMethod`);function pf(e,t,n,r){let i=e.__methods[t],a=i.chainingBehavior;i.chainingBehavior=b(function(){let e=r(a).call(this);if(e!==void 0)return e;let t=new T;return hu(this,t),t},`overwritingChainableMethodGetter`);let o=i.method;i.method=b(function(){let e=n(o).apply(this,arguments);if(e!==void 0)return e;let t=new T;return hu(this,t),t},`overwritingChainableMethodWrapper`)}b(pf,`overwriteChainableMethod`);function mf(e,t){return w(e)<w(t)?-1:1}b(mf,`compareByInspect`);function hf(e){return typeof Object.getOwnPropertySymbols==`function`?Object.getOwnPropertySymbols(e).filter(function(t){return Object.getOwnPropertyDescriptor(e,t)?.enumerable}):[]}b(hf,`getOwnEnumerablePropertySymbols`);function gf(e){return Object.keys(e).concat(hf(e))}b(gf,`getOwnEnumerableProperties`);var _f=Number.isNaN;function vf(e){let t=S(e);return[`Array`,`Object`,`Function`].indexOf(t)!==-1}b(vf,`isObjectType`);function yf(e,t){let n=x(e,`operator`),r=x(e,`negate`),i=t[3],a=r?t[2]:t[1];if(n)return String(n);if(typeof a==`function`&&(a=a()),!(a||=``))return;let o=String(a);if(/\shave\s/.test(o))return;let s=vf(i);return/\snot\s/.test(o)?s?`notDeepStrictEqual`:`notStrictEqual`:s?`deepStrictEqual`:`strictEqual`}b(yf,`getOperator`);function bf(e){return e.name}b(bf,`getName`);function xf(e){return Object.prototype.toString.call(e)===`[object RegExp]`}b(xf,`isRegExp`);function Sf(e){return[`Number`,`BigInt`].includes(S(e))}b(Sf,`isNumeric`);var{flag:E}=nc;[`to`,`be`,`been`,`is`,`and`,`has`,`have`,`with`,`that`,`which`,`at`,`of`,`same`,`but`,`does`,`still`,`also`].forEach(function(e){T.addProperty(e)}),T.addProperty(`not`,function(){E(this,`negate`,!0)}),T.addProperty(`deep`,function(){E(this,`deep`,!0)}),T.addProperty(`nested`,function(){E(this,`nested`,!0)}),T.addProperty(`own`,function(){E(this,`own`,!0)}),T.addProperty(`ordered`,function(){E(this,`ordered`,!0)}),T.addProperty(`any`,function(){E(this,`any`,!0),E(this,`all`,!1)}),T.addProperty(`all`,function(){E(this,`all`,!0),E(this,`any`,!1)});var Cf={function:[`function`,`asyncfunction`,`generatorfunction`,`asyncgeneratorfunction`],asyncfunction:[`asyncfunction`,`asyncgeneratorfunction`],generatorfunction:[`generatorfunction`,`asyncgeneratorfunction`],asyncgeneratorfunction:[`asyncgeneratorfunction`]};function wf(e,t){t&&E(this,`message`,t),e=e.toLowerCase();let n=E(this,`object`),r=~[`a`,`e`,`i`,`o`,`u`].indexOf(e.charAt(0))?`an `:`a `,i=S(n).toLowerCase();Cf.function.includes(e)?this.assert(Cf[e].includes(i),`expected #{this} to be `+r+e,`expected #{this} not to be `+r+e):this.assert(e===i,`expected #{this} to be `+r+e,`expected #{this} not to be `+r+e)}b(wf,`an`),T.addChainableMethod(`an`,wf),T.addChainableMethod(`a`,wf);function Tf(e,t){return _f(e)&&_f(t)||e===t}b(Tf,`SameValueZero`);function Ef(){E(this,`contains`,!0)}b(Ef,`includeChainingBehavior`);function ep(e,t){t&&E(this,`message`,t);let n=E(this,`object`),r=S(n).toLowerCase(),i=E(this,`message`),a=E(this,`negate`),o=E(this,`ssfi`),s=E(this,`deep`),c=s?`deep `:``,l=s?E(this,`eql`):Tf;i=i?i+`: `:``;let u=!1;switch(r){case`string`:u=n.indexOf(e)!==-1;break;case`weakset`:if(s)throw new C(i+`unable to use .deep.include with WeakSet`,void 0,o);u=n.has(e);break;case`map`:n.forEach(function(t){u||=l(t,e)});break;case`set`:s?n.forEach(function(t){u||=l(t,e)}):u=n.has(e);break;case`array`:u=s?n.some(function(t){return l(t,e)}):n.indexOf(e)!==-1;break;default:{if(e!==Object(e))throw new C(i+`the given combination of arguments (`+r+` and `+S(e).toLowerCase()+`) is invalid for this assertion. You can use an array, a map, an object, a set, a string, or a weakset instead of a `+S(e).toLowerCase(),void 0,o);let t=Object.keys(e),s=null,c=0;if(t.forEach(function(r){let i=new T(n);if(hu(this,i,!0),E(i,`lockSsfi`,!0),!a||t.length===1)i.property(r,e[r]);else try{i.property(r,e[r])}catch(e){if(!rc.compatibleConstructor(e,C))throw e;s===null&&(s=e),c++}},this),a&&t.length>1&&c===t.length)throw s;return}}this.assert(u,`expected #{this} to `+c+`include `+w(e),`expected #{this} to not `+c+`include `+w(e))}b(ep,`include`),T.addChainableMethod(`include`,ep,Ef),T.addChainableMethod(`contain`,ep,Ef),T.addChainableMethod(`contains`,ep,Ef),T.addChainableMethod(`includes`,ep,Ef),T.addProperty(`ok`,function(){this.assert(E(this,`object`),`expected #{this} to be truthy`,`expected #{this} to be falsy`)}),T.addProperty(`true`,function(){this.assert(!0===E(this,`object`),`expected #{this} to be true`,`expected #{this} to be false`,!E(this,`negate`))}),T.addProperty(`numeric`,function(){let e=E(this,`object`);this.assert([`Number`,`BigInt`].includes(S(e)),`expected #{this} to be numeric`,`expected #{this} to not be numeric`,!E(this,`negate`))}),T.addProperty(`callable`,function(){let e=E(this,`object`),t=E(this,`ssfi`),n=E(this,`message`),r=n?`${n}: `:``,i=E(this,`negate`),a=i?`${r}expected ${w(e)} not to be a callable function`:`${r}expected ${w(e)} to be a callable function`,o=[`Function`,`AsyncFunction`,`GeneratorFunction`,`AsyncGeneratorFunction`].includes(S(e));if(o&&i||!o&&!i)throw new C(a,void 0,t)}),T.addProperty(`false`,function(){this.assert(!1===E(this,`object`),`expected #{this} to be false`,`expected #{this} to be true`,!!E(this,`negate`))}),T.addProperty(`null`,function(){this.assert(E(this,`object`)===null,`expected #{this} to be null`,`expected #{this} not to be null`)}),T.addProperty(`undefined`,function(){this.assert(E(this,`object`)===void 0,`expected #{this} to be undefined`,`expected #{this} not to be undefined`)}),T.addProperty(`NaN`,function(){this.assert(_f(E(this,`object`)),`expected #{this} to be NaN`,`expected #{this} not to be NaN`)});function tp(){let e=E(this,`object`);this.assert(e!=null,`expected #{this} to exist`,`expected #{this} to not exist`)}b(tp,`assertExist`),T.addProperty(`exist`,tp),T.addProperty(`exists`,tp),T.addProperty(`empty`,function(){let e=E(this,`object`),t=E(this,`ssfi`),n=E(this,`message`),r;switch(n=n?n+`: `:``,S(e).toLowerCase()){case`array`:case`string`:r=e.length;break;case`map`:case`set`:r=e.size;break;case`weakmap`:case`weakset`:throw new C(n+`.empty was passed a weak collection`,void 0,t);case`function`:throw new C((n+`.empty was passed a function `+bf(e)).trim(),void 0,t);default:if(e!==Object(e))throw new C(n+`.empty was passed non-string primitive `+w(e),void 0,t);r=Object.keys(e).length}this.assert(r===0,`expected #{this} to be empty`,`expected #{this} not to be empty`)});function np(){let e=S(E(this,`object`));this.assert(e===`Arguments`,`expected #{this} to be arguments but got `+e,`expected #{this} to not be arguments`)}b(np,`checkArguments`),T.addProperty(`arguments`,np),T.addProperty(`Arguments`,np);function rp(e,t){t&&E(this,`message`,t);let n=E(this,`object`);if(E(this,`deep`)){let t=E(this,`lockSsfi`);E(this,`lockSsfi`,!0),this.eql(e),E(this,`lockSsfi`,t)}else this.assert(e===n,`expected #{this} to equal #{exp}`,`expected #{this} to not equal #{exp}`,e,this._obj,!0)}b(rp,`assertEqual`),T.addMethod(`equal`,rp),T.addMethod(`equals`,rp),T.addMethod(`eq`,rp);function ip(e,t){t&&E(this,`message`,t);let n=E(this,`eql`);this.assert(n(e,E(this,`object`)),`expected #{this} to deeply equal #{exp}`,`expected #{this} to not deeply equal #{exp}`,e,this._obj,!0)}b(ip,`assertEql`),T.addMethod(`eql`,ip),T.addMethod(`eqls`,ip);function ap(e,t){t&&E(this,`message`,t);let n=E(this,`object`),r=E(this,`doLength`),i=E(this,`message`),a=i?i+`: `:``,o=E(this,`ssfi`),s=S(n).toLowerCase(),c=S(e).toLowerCase();if(r&&s!==`map`&&s!==`set`&&new T(n,i,o,!0).to.have.property(`length`),!r&&s===`date`&&c!==`date`)throw new C(a+`the argument to above must be a date`,void 0,o);if(!Sf(e)&&(r||Sf(n)))throw new C(a+`the argument to above must be a number`,void 0,o);if(!r&&s!==`date`&&!Sf(n)){let e=s===`string`?`'`+n+`'`:n;throw new C(a+`expected `+e+` to be a number or a date`,void 0,o)}if(r){let t=`length`,r;s===`map`||s===`set`?(t=`size`,r=n.size):r=n.length,this.assert(r>e,`expected #{this} to have a `+t+` above #{exp} but got #{act}`,`expected #{this} to not have a `+t+` above #{exp}`,e,r)}else this.assert(n>e,`expected #{this} to be above #{exp}`,`expected #{this} to be at most #{exp}`,e)}b(ap,`assertAbove`),T.addMethod(`above`,ap),T.addMethod(`gt`,ap),T.addMethod(`greaterThan`,ap);function op(e,t){t&&E(this,`message`,t);let n=E(this,`object`),r=E(this,`doLength`),i=E(this,`message`),a=i?i+`: `:``,o=E(this,`ssfi`),s=S(n).toLowerCase(),c=S(e).toLowerCase(),l,u=!0;if(r&&s!==`map`&&s!==`set`&&new T(n,i,o,!0).to.have.property(`length`),!r&&s===`date`&&c!==`date`)l=a+`the argument to least must be a date`;else if(!Sf(e)&&(r||Sf(n)))l=a+`the argument to least must be a number`;else if(!r&&s!==`date`&&!Sf(n)){let e=s===`string`?`'`+n+`'`:n;l=a+`expected `+e+` to be a number or a date`}else u=!1;if(u)throw new C(l,void 0,o);if(r){let t=`length`,r;s===`map`||s===`set`?(t=`size`,r=n.size):r=n.length,this.assert(r>=e,`expected #{this} to have a `+t+` at least #{exp} but got #{act}`,`expected #{this} to have a `+t+` below #{exp}`,e,r)}else this.assert(n>=e,`expected #{this} to be at least #{exp}`,`expected #{this} to be below #{exp}`,e)}b(op,`assertLeast`),T.addMethod(`least`,op),T.addMethod(`gte`,op),T.addMethod(`greaterThanOrEqual`,op);function sp(e,t){t&&E(this,`message`,t);let n=E(this,`object`),r=E(this,`doLength`),i=E(this,`message`),a=i?i+`: `:``,o=E(this,`ssfi`),s=S(n).toLowerCase(),c=S(e).toLowerCase(),l,u=!0;if(r&&s!==`map`&&s!==`set`&&new T(n,i,o,!0).to.have.property(`length`),!r&&s===`date`&&c!==`date`)l=a+`the argument to below must be a date`;else if(!Sf(e)&&(r||Sf(n)))l=a+`the argument to below must be a number`;else if(!r&&s!==`date`&&!Sf(n)){let e=s===`string`?`'`+n+`'`:n;l=a+`expected `+e+` to be a number or a date`}else u=!1;if(u)throw new C(l,void 0,o);if(r){let t=`length`,r;s===`map`||s===`set`?(t=`size`,r=n.size):r=n.length,this.assert(r<e,`expected #{this} to have a `+t+` below #{exp} but got #{act}`,`expected #{this} to not have a `+t+` below #{exp}`,e,r)}else this.assert(n<e,`expected #{this} to be below #{exp}`,`expected #{this} to be at least #{exp}`,e)}b(sp,`assertBelow`),T.addMethod(`below`,sp),T.addMethod(`lt`,sp),T.addMethod(`lessThan`,sp);function cp(e,t){t&&E(this,`message`,t);let n=E(this,`object`),r=E(this,`doLength`),i=E(this,`message`),a=i?i+`: `:``,o=E(this,`ssfi`),s=S(n).toLowerCase(),c=S(e).toLowerCase(),l,u=!0;if(r&&s!==`map`&&s!==`set`&&new T(n,i,o,!0).to.have.property(`length`),!r&&s===`date`&&c!==`date`)l=a+`the argument to most must be a date`;else if(!Sf(e)&&(r||Sf(n)))l=a+`the argument to most must be a number`;else if(!r&&s!==`date`&&!Sf(n)){let e=s===`string`?`'`+n+`'`:n;l=a+`expected `+e+` to be a number or a date`}else u=!1;if(u)throw new C(l,void 0,o);if(r){let t=`length`,r;s===`map`||s===`set`?(t=`size`,r=n.size):r=n.length,this.assert(r<=e,`expected #{this} to have a `+t+` at most #{exp} but got #{act}`,`expected #{this} to have a `+t+` above #{exp}`,e,r)}else this.assert(n<=e,`expected #{this} to be at most #{exp}`,`expected #{this} to be above #{exp}`,e)}b(cp,`assertMost`),T.addMethod(`most`,cp),T.addMethod(`lte`,cp),T.addMethod(`lessThanOrEqual`,cp),T.addMethod(`within`,function(e,t,n){n&&E(this,`message`,n);let r=E(this,`object`),i=E(this,`doLength`),a=E(this,`message`),o=a?a+`: `:``,s=E(this,`ssfi`),c=S(r).toLowerCase(),l=S(e).toLowerCase(),u=S(t).toLowerCase(),d,f=!0,p=l===`date`&&u===`date`?e.toISOString()+`..`+t.toISOString():e+`..`+t;if(i&&c!==`map`&&c!==`set`&&new T(r,a,s,!0).to.have.property(`length`),!i&&c===`date`&&(l!==`date`||u!==`date`))d=o+`the arguments to within must be dates`;else if((!Sf(e)||!Sf(t))&&(i||Sf(r)))d=o+`the arguments to within must be numbers`;else if(!i&&c!==`date`&&!Sf(r)){let e=c===`string`?`'`+r+`'`:r;d=o+`expected `+e+` to be a number or a date`}else f=!1;if(f)throw new C(d,void 0,s);if(i){let n=`length`,i;c===`map`||c===`set`?(n=`size`,i=r.size):i=r.length,this.assert(i>=e&&i<=t,`expected #{this} to have a `+n+` within `+p,`expected #{this} to not have a `+n+` within `+p)}else this.assert(r>=e&&r<=t,`expected #{this} to be within `+p,`expected #{this} to not be within `+p)});function lp(e,t){t&&E(this,`message`,t);let n=E(this,`object`),r=E(this,`ssfi`),i=E(this,`message`),a;try{a=n instanceof e}catch(t){throw t instanceof TypeError?(i=i?i+`: `:``,new C(i+`The instanceof assertion needs a constructor but `+S(e)+` was given.`,void 0,r)):t}let o=bf(e);o??=`an unnamed constructor`,this.assert(a,`expected #{this} to be an instance of `+o,`expected #{this} to not be an instance of `+o)}b(lp,`assertInstanceOf`),T.addMethod(`instanceof`,lp),T.addMethod(`instanceOf`,lp);function up(e,t,n){n&&E(this,`message`,n);let r=E(this,`nested`),i=E(this,`own`),a=E(this,`message`),o=E(this,`object`),s=E(this,`ssfi`),c=typeof e;if(a=a?a+`: `:``,r){if(c!==`string`)throw new C(a+`the argument to property must be a string when using nested syntax`,void 0,s)}else if(c!==`string`&&c!==`number`&&c!==`symbol`)throw new C(a+`the argument to property must be a string, number, or symbol`,void 0,s);if(r&&i)throw new C(a+`The "nested" and "own" flags cannot be combined.`,void 0,s);if(o==null)throw new C(a+`Target cannot be null or undefined.`,void 0,s);let l=E(this,`deep`),u=E(this,`negate`),d=r?hd(o,e):null,f=r?d.value:o[e],p=l?E(this,`eql`):(e,t)=>e===t,m=``,h;l&&(m+=`deep `),i&&(m+=`own `),r&&(m+=`nested `),m+=`property `,h=i?Object.prototype.hasOwnProperty.call(o,e):r?d.exists:fd(o,e),u&&arguments.length!==1||this.assert(h,`expected #{this} to have `+m+w(e),`expected #{this} to not have `+m+w(e)),arguments.length>1&&this.assert(h&&p(t,f),`expected #{this} to have `+m+w(e)+` of #{exp}, but got #{act}`,`expected #{this} to not have `+m+w(e)+` of #{act}`,t,f),E(this,`object`,f)}b(up,`assertProperty`),T.addMethod(`property`,up);function dp(e,t,n){E(this,`own`,!0),up.apply(this,arguments)}b(dp,`assertOwnProperty`),T.addMethod(`ownProperty`,dp),T.addMethod(`haveOwnProperty`,dp);function fp(e,t,n){typeof t==`string`&&(n=t,t=null),n&&E(this,`message`,n);let r=E(this,`object`),i=Object.getOwnPropertyDescriptor(Object(r),e),a=E(this,`eql`);i&&t?this.assert(a(t,i),`expected the own property descriptor for `+w(e)+` on #{this} to match `+w(t)+`, got `+w(i),`expected the own property descriptor for `+w(e)+` on #{this} to not match `+w(t),t,i,!0):this.assert(i,`expected #{this} to have an own property descriptor for `+w(e),`expected #{this} to not have an own property descriptor for `+w(e)),E(this,`object`,i)}b(fp,`assertOwnPropertyDescriptor`),T.addMethod(`ownPropertyDescriptor`,fp),T.addMethod(`haveOwnPropertyDescriptor`,fp);function pp(){E(this,`doLength`,!0)}b(pp,`assertLengthChain`);function mp(e,t){t&&E(this,`message`,t);let n=E(this,`object`),r=S(n).toLowerCase(),i=E(this,`message`),a=E(this,`ssfi`),o=`length`,s;switch(r){case`map`:case`set`:o=`size`,s=n.size;break;default:new T(n,i,a,!0).to.have.property(`length`),s=n.length}this.assert(s==e,`expected #{this} to have a `+o+` of #{exp} but got #{act}`,`expected #{this} to not have a `+o+` of #{act}`,e,s)}b(mp,`assertLength`),T.addChainableMethod(`length`,mp,pp),T.addChainableMethod(`lengthOf`,mp,pp);function hp(e,t){t&&E(this,`message`,t);let n=E(this,`object`);this.assert(e.exec(n),`expected #{this} to match `+e,`expected #{this} not to match `+e)}b(hp,`assertMatch`),T.addMethod(`match`,hp),T.addMethod(`matches`,hp),T.addMethod(`string`,function(e,t){t&&E(this,`message`,t);let n=E(this,`object`);new T(n,E(this,`message`),E(this,`ssfi`),!0).is.a(`string`),this.assert(~n.indexOf(e),`expected #{this} to contain `+w(e),`expected #{this} to not contain `+w(e))});function gp(e){let t=E(this,`object`),n=S(t),r=S(e),i=E(this,`ssfi`),a=E(this,`deep`),o,s=``,c,l=!0,u=E(this,`message`);u=u?u+`: `:``;let d=u+`when testing keys against an object or an array you must give a single Array|Object|String argument or multiple String arguments`;if(n===`Map`||n===`Set`)s=a?`deeply `:``,c=[],t.forEach(function(e,t){c.push(t)}),r!==`Array`&&(e=Array.prototype.slice.call(arguments));else{switch(c=gf(t),r){case`Array`:if(arguments.length>1)throw new C(d,void 0,i);break;case`Object`:if(arguments.length>1)throw new C(d,void 0,i);e=Object.keys(e);break;default:e=Array.prototype.slice.call(arguments)}e=e.map(function(e){return typeof e==`symbol`?e:String(e)})}if(!e.length)throw new C(u+`keys required`,void 0,i);let f=e.length,p=E(this,`any`),m=E(this,`all`),h=e,g=a?E(this,`eql`):(e,t)=>e===t;!p&&!m&&(m=!0);let ee=[...new Set(h)];if(p&&(l=ee.some(function(e){return c.some(function(t){return g(e,t)})})),m&&(l=ee.every(function(e){return c.some(function(t){return g(e,t)})}),E(this,`contains`)||(l&&=ee.length==c.length)),f>1){e=e.map(function(e){return w(e)});let t=e.pop();m&&(o=e.join(`, `)+`, and `+t),p&&(o=e.join(`, `)+`, or `+t)}else o=w(e[0]);o=(f>1?`keys `:`key `)+o,o=(E(this,`contains`)?`contain `:`have `)+o,this.assert(l,`expected #{this} to `+s+o,`expected #{this} to not `+s+o,h.slice(0).sort(mf),c.sort(mf),!0)}b(gp,`assertKeys`),T.addMethod(`keys`,gp),T.addMethod(`key`,gp);function _p(e,t,n){n&&E(this,`message`,n);let r=E(this,`object`),i=E(this,`ssfi`),a=E(this,`message`),o=E(this,`negate`)||!1;new T(r,a,i,!0).is.a(`function`),(xf(e)||typeof e==`string`)&&(t=e,e=null);let s,c=!1;try{r()}catch(e){c=!0,s=e}let l=e===void 0&&t===void 0,u=!!(e&&t),d=!1,f=!1;if(l||!l&&!o){let t=`an error`;e instanceof Error?t=`#{exp}`:e&&(t=rc.getConstructorName(e));let n=s;if(s instanceof Error)n=s.toString();else if(typeof s==`string`)n=s;else if(s&&(typeof s==`object`||typeof s==`function`))try{n=rc.getConstructorName(s)}catch{}this.assert(c,`expected #{this} to throw `+t,`expected #{this} to not throw an error but #{act} was thrown`,e&&e.toString(),n)}if(e&&s&&(e instanceof Error&&rc.compatibleInstance(s,e)===o&&(u&&o?d=!0:this.assert(o,`expected #{this} to throw #{exp} but #{act} was thrown`,`expected #{this} to not throw #{exp}`+(s&&!o?` but #{act} was thrown`:``),e.toString(),s.toString())),rc.compatibleConstructor(s,e)===o&&(u&&o?d=!0:this.assert(o,`expected #{this} to throw #{exp} but #{act} was thrown`,`expected #{this} to not throw #{exp}`+(s?` but #{act} was thrown`:``),e instanceof Error?e.toString():e&&rc.getConstructorName(e),s instanceof Error?s.toString():s&&rc.getConstructorName(s)))),s&&t!=null){let e=`including`;xf(t)&&(e=`matching`),rc.compatibleMessage(s,t)===o&&(u&&o?f=!0:this.assert(o,`expected #{this} to throw error `+e+` #{exp} but got #{act}`,`expected #{this} to throw error not `+e+` #{exp}`,t,rc.getMessage(s)))}d&&f&&this.assert(o,`expected #{this} to throw #{exp} but #{act} was thrown`,`expected #{this} to not throw #{exp}`+(s?` but #{act} was thrown`:``),e instanceof Error?e.toString():e&&rc.getConstructorName(e),s instanceof Error?s.toString():s&&rc.getConstructorName(s)),E(this,`object`,s)}b(_p,`assertThrows`),T.addMethod(`throw`,_p),T.addMethod(`throws`,_p),T.addMethod(`Throw`,_p);function vp(e,t){t&&E(this,`message`,t);let n=E(this,`object`),r=E(this,`itself`),i=typeof n==`function`&&!r?n.prototype[e]:n[e];this.assert(typeof i==`function`,`expected #{this} to respond to `+w(e),`expected #{this} to not respond to `+w(e))}b(vp,`respondTo`),T.addMethod(`respondTo`,vp),T.addMethod(`respondsTo`,vp),T.addProperty(`itself`,function(){E(this,`itself`,!0)});function yp(e,t){t&&E(this,`message`,t);let n=e(E(this,`object`));this.assert(n,`expected #{this} to satisfy `+pu(e),`expected #{this} to not satisfy`+pu(e),!E(this,`negate`),n)}b(yp,`satisfy`),T.addMethod(`satisfy`,yp),T.addMethod(`satisfies`,yp);function bp(e,t,n){n&&E(this,`message`,n);let r=E(this,`object`),i=E(this,`message`),a=E(this,`ssfi`);new T(r,i,a,!0).is.numeric;let o="A `delta` value is required for `closeTo`";if(t==null||(new T(t,i,a,!0).is.numeric,o="A `expected` value is required for `closeTo`",e==null))throw new C(i?`${i}: ${o}`:o,void 0,a);new T(e,i,a,!0).is.numeric;let s=b(e=>e<0?-e:e,`abs`),c=b(e=>parseFloat(parseFloat(e).toPrecision(12)),`strip`);this.assert(c(s(r-e))<=t,`expected #{this} to be close to `+e+` +/- `+t,`expected #{this} not to be close to `+e+` +/- `+t)}b(bp,`closeTo`),T.addMethod(`closeTo`,bp),T.addMethod(`approximately`,bp);function xp(e,t,n,r,i){let a=Array.from(t),o=Array.from(e);if(!r){if(o.length!==a.length)return!1;a=a.slice()}return o.every(function(e,t){if(i)return n?n(e,a[t]):e===a[t];if(!n){let t=a.indexOf(e);return t!==-1&&(r||a.splice(t,1),!0)}return a.some(function(t,i){return n(e,t)?(r||a.splice(i,1),!0):!1})})}b(xp,`isSubsetOf`),T.addMethod(`members`,function(e,t){t&&E(this,`message`,t);let n=E(this,`object`),r=E(this,`message`),i=E(this,`ssfi`);new T(n,r,i,!0).to.be.iterable,new T(e,r,i,!0).to.be.iterable;let a=E(this,`contains`),o=E(this,`ordered`),s,c,l;a?(s=o?`an ordered superset`:`a superset`,c=`expected #{this} to be `+s+` of #{exp}`,l=`expected #{this} to not be `+s+` of #{exp}`):(s=o?`ordered members`:`members`,c=`expected #{this} to have the same `+s+` as #{exp}`,l=`expected #{this} to not have the same `+s+` as #{exp}`);let u=E(this,`deep`)?E(this,`eql`):void 0;this.assert(xp(e,n,u,a,o),c,l,e,n,!0)}),T.addProperty(`iterable`,function(e){e&&E(this,`message`,e);let t=E(this,`object`);this.assert(t!=null&&typeof t[Symbol.iterator]==`function`,`expected #{this} to be an iterable`,`expected #{this} to not be an iterable`,t)});function Sp(e,t){t&&E(this,`message`,t);let n=E(this,`object`),r=E(this,`message`),i=E(this,`ssfi`),a=E(this,`contains`),o=E(this,`deep`),s=E(this,`eql`);new T(e,r,i,!0).to.be.an(`array`),a?this.assert(e.some(function(e){return n.indexOf(e)>-1||o&&Array.isArray(n)&&n.some(function(t){return s(t,e)})}),`expected #{this} to `+(o?`deeply `:``)+`contain one of #{exp}`,`expected #{this} to not `+(o?`deeply `:``)+`contain one of #{exp}`,e,n):o?this.assert(e.some(function(e){return s(n,e)}),`expected #{this} to deeply equal one of #{exp}`,`expected #{this} to not deeply equal one of #{exp}`,e,n):this.assert(e.indexOf(n)>-1,`expected #{this} to be one of #{exp}`,`expected #{this} to not be one of #{exp}`,e,n)}b(Sp,`oneOf`),T.addMethod(`oneOf`,Sp);function Cp(e,t,n){n&&E(this,`message`,n);let r=E(this,`object`),i=E(this,`message`),a=E(this,`ssfi`),o;new T(r,i,a,!0).is.a(`function`),t==null?(new T(e,i,a,!0).is.a(`function`),o=e()):(new T(e,i,a,!0).to.have.property(t),o=e[t]),r();let s=t==null?e():e[t],c=t==null?o:`.`+t;E(this,`deltaMsgObj`,c),E(this,`initialDeltaValue`,o),E(this,`finalDeltaValue`,s),E(this,`deltaBehavior`,`change`),E(this,`realDelta`,s!==o),this.assert(o!==s,`expected `+c+` to change`,`expected `+c+` to not change`)}b(Cp,`assertChanges`),T.addMethod(`change`,Cp),T.addMethod(`changes`,Cp);function wp(e,t,n){n&&E(this,`message`,n);let r=E(this,`object`),i=E(this,`message`),a=E(this,`ssfi`),o;new T(r,i,a,!0).is.a(`function`),t==null?(new T(e,i,a,!0).is.a(`function`),o=e()):(new T(e,i,a,!0).to.have.property(t),o=e[t]),new T(o,i,a,!0).is.a(`number`),r();let s=t==null?e():e[t],c=t==null?o:`.`+t;E(this,`deltaMsgObj`,c),E(this,`initialDeltaValue`,o),E(this,`finalDeltaValue`,s),E(this,`deltaBehavior`,`increase`),E(this,`realDelta`,s-o),this.assert(s-o>0,`expected `+c+` to increase`,`expected `+c+` to not increase`)}b(wp,`assertIncreases`),T.addMethod(`increase`,wp),T.addMethod(`increases`,wp);function Tp(e,t,n){n&&E(this,`message`,n);let r=E(this,`object`),i=E(this,`message`),a=E(this,`ssfi`),o;new T(r,i,a,!0).is.a(`function`),t==null?(new T(e,i,a,!0).is.a(`function`),o=e()):(new T(e,i,a,!0).to.have.property(t),o=e[t]),new T(o,i,a,!0).is.a(`number`),r();let s=t==null?e():e[t],c=t==null?o:`.`+t;E(this,`deltaMsgObj`,c),E(this,`initialDeltaValue`,o),E(this,`finalDeltaValue`,s),E(this,`deltaBehavior`,`decrease`),E(this,`realDelta`,o-s),this.assert(s-o<0,`expected `+c+` to decrease`,`expected `+c+` to not decrease`)}b(Tp,`assertDecreases`),T.addMethod(`decrease`,Tp),T.addMethod(`decreases`,Tp);function Ep(e,t){t&&E(this,`message`,t);let n=E(this,`deltaMsgObj`),r=E(this,`initialDeltaValue`),i=E(this,`finalDeltaValue`),a=E(this,`deltaBehavior`),o=E(this,`realDelta`),s;s=a===`change`?Math.abs(i-r)===Math.abs(e):o===Math.abs(e),this.assert(s,`expected `+n+` to `+a+` by `+e,`expected `+n+` to not `+a+` by `+e)}b(Ep,`assertDelta`),T.addMethod(`by`,Ep),T.addProperty(`extensible`,function(){let e=E(this,`object`),t=e===Object(e)&&Object.isExtensible(e);this.assert(t,`expected #{this} to be extensible`,`expected #{this} to not be extensible`)}),T.addProperty(`sealed`,function(){let e=E(this,`object`),t=e!==Object(e)||Object.isSealed(e);this.assert(t,`expected #{this} to be sealed`,`expected #{this} to not be sealed`)}),T.addProperty(`frozen`,function(){let e=E(this,`object`),t=e!==Object(e)||Object.isFrozen(e);this.assert(t,`expected #{this} to be frozen`,`expected #{this} to not be frozen`)}),T.addProperty(`finite`,function(e){let t=E(this,`object`);this.assert(typeof t==`number`&&isFinite(t),`expected #{this} to be a finite number`,`expected #{this} to not be a finite number`)});function em(e,t){return e===t?!0:typeof t==typeof e?typeof e!=`object`||!e?e===t:t?Array.isArray(e)?Array.isArray(t)?e.every(function(e){return t.some(function(t){return em(e,t)})}):!1:e instanceof Date?t instanceof Date&&e.getTime()===t.getTime():Object.keys(e).every(function(n){let r=e[n],i=t[n];return typeof r==`object`&&r&&i!==null?em(r,i):typeof r==`function`?r(i):i===r}):!1:!1}b(em,`compareSubset`),T.addMethod(`containSubset`,function(e){let t=x(this,`object`),n=fu.showDiff;this.assert(em(e,t),`expected #{act} to contain subset #{exp}`,`expected #{act} to not contain subset #{exp}`,e,t,n)});function tm(e,t){return new T(e,t)}b(tm,`expect`),tm.fail=function(e,t,n,r){let i=n;throw arguments.length<2&&(i=e,e=void 0),new C(i||`expect.fail()`,{actual:e,expected:t,operator:r},tm.fail)};var nm={};ec(nm,{Should:()=>am,should:()=>im});function rm(){function e(){return this instanceof String||this instanceof Number||this instanceof Boolean||typeof Symbol==`function`&&this instanceof Symbol||typeof BigInt==`function`&&this instanceof BigInt?new T(this.valueOf(),null,e):new T(this,null,e)}b(e,`shouldGetter`);function t(e){Object.defineProperty(this,"should",{value:e,enumerable:!0,configurable:!0,writable:!0})}b(t,`shouldSetter`),Object.defineProperty(Object.prototype,"should",{set:t,get:e,configurable:!0});let n={};return n.fail=function(e,t,r,i){throw arguments.length<2&&(r=e,e=void 0),r||=`should.fail()`,new C(r,{actual:e,expected:t,operator:i},n.fail)},n.equal=function(e,t,n){new T(e,n).to.equal(t)},n.Throw=function(e,t,n,r){new T(e,r).to.Throw(t,n)},n.exist=function(e,t){new T(e,t).to.exist},n.not={},n.not.equal=function(e,t,n){new T(e,n).to.not.equal(t)},n.not.Throw=function(e,t,n,r){new T(e,r).to.not.Throw(t,n)},n.not.exist=function(e,t){new T(e,t).to.not.exist},n.throw=n.Throw,n.not.throw=n.not.Throw,n}b(rm,`loadShould`);var im=rm,am=rm;function D(e,t){new T(null,null,D,!0).assert(e,t,`[ negation message unavailable ]`)}b(D,`assert`),D.fail=function(e,t,n,r){throw arguments.length<2&&(n=e,e=void 0),n||=`assert.fail()`,new C(n,{actual:e,expected:t,operator:r},D.fail)},D.isOk=function(e,t){new T(e,t,D.isOk,!0).is.ok},D.isNotOk=function(e,t){new T(e,t,D.isNotOk,!0).is.not.ok},D.equal=function(e,t,n){let r=new T(e,n,D.equal,!0);r.assert(t==x(r,`object`),`expected #{this} to equal #{exp}`,`expected #{this} to not equal #{act}`,t,e,!0)},D.notEqual=function(e,t,n){let r=new T(e,n,D.notEqual,!0);r.assert(t!=x(r,`object`),`expected #{this} to not equal #{exp}`,`expected #{this} to equal #{act}`,t,e,!0)},D.strictEqual=function(e,t,n){new T(e,n,D.strictEqual,!0).to.equal(t)},D.notStrictEqual=function(e,t,n){new T(e,n,D.notStrictEqual,!0).to.not.equal(t)},D.deepEqual=D.deepStrictEqual=function(e,t,n){new T(e,n,D.deepEqual,!0).to.eql(t)},D.notDeepEqual=function(e,t,n){new T(e,n,D.notDeepEqual,!0).to.not.eql(t)},D.isAbove=function(e,t,n){new T(e,n,D.isAbove,!0).to.be.above(t)},D.isAtLeast=function(e,t,n){new T(e,n,D.isAtLeast,!0).to.be.least(t)},D.isBelow=function(e,t,n){new T(e,n,D.isBelow,!0).to.be.below(t)},D.isAtMost=function(e,t,n){new T(e,n,D.isAtMost,!0).to.be.most(t)},D.isTrue=function(e,t){new T(e,t,D.isTrue,!0).is.true},D.isNotTrue=function(e,t){new T(e,t,D.isNotTrue,!0).to.not.equal(!0)},D.isFalse=function(e,t){new T(e,t,D.isFalse,!0).is.false},D.isNotFalse=function(e,t){new T(e,t,D.isNotFalse,!0).to.not.equal(!1)},D.isNull=function(e,t){new T(e,t,D.isNull,!0).to.equal(null)},D.isNotNull=function(e,t){new T(e,t,D.isNotNull,!0).to.not.equal(null)},D.isNaN=function(e,t){new T(e,t,D.isNaN,!0).to.be.NaN},D.isNotNaN=function(e,t){new T(e,t,D.isNotNaN,!0).not.to.be.NaN},D.exists=function(e,t){new T(e,t,D.exists,!0).to.exist},D.notExists=function(e,t){new T(e,t,D.notExists,!0).to.not.exist},D.isUndefined=function(e,t){new T(e,t,D.isUndefined,!0).to.equal(void 0)},D.isDefined=function(e,t){new T(e,t,D.isDefined,!0).to.not.equal(void 0)},D.isCallable=function(e,t){new T(e,t,D.isCallable,!0).is.callable},D.isNotCallable=function(e,t){new T(e,t,D.isNotCallable,!0).is.not.callable},D.isObject=function(e,t){new T(e,t,D.isObject,!0).to.be.a(`object`)},D.isNotObject=function(e,t){new T(e,t,D.isNotObject,!0).to.not.be.a(`object`)},D.isArray=function(e,t){new T(e,t,D.isArray,!0).to.be.an(`array`)},D.isNotArray=function(e,t){new T(e,t,D.isNotArray,!0).to.not.be.an(`array`)},D.isString=function(e,t){new T(e,t,D.isString,!0).to.be.a(`string`)},D.isNotString=function(e,t){new T(e,t,D.isNotString,!0).to.not.be.a(`string`)},D.isNumber=function(e,t){new T(e,t,D.isNumber,!0).to.be.a(`number`)},D.isNotNumber=function(e,t){new T(e,t,D.isNotNumber,!0).to.not.be.a(`number`)},D.isNumeric=function(e,t){new T(e,t,D.isNumeric,!0).is.numeric},D.isNotNumeric=function(e,t){new T(e,t,D.isNotNumeric,!0).is.not.numeric},D.isFinite=function(e,t){new T(e,t,D.isFinite,!0).to.be.finite},D.isBoolean=function(e,t){new T(e,t,D.isBoolean,!0).to.be.a(`boolean`)},D.isNotBoolean=function(e,t){new T(e,t,D.isNotBoolean,!0).to.not.be.a(`boolean`)},D.typeOf=function(e,t,n){new T(e,n,D.typeOf,!0).to.be.a(t)},D.notTypeOf=function(e,t,n){new T(e,n,D.notTypeOf,!0).to.not.be.a(t)},D.instanceOf=function(e,t,n){new T(e,n,D.instanceOf,!0).to.be.instanceOf(t)},D.notInstanceOf=function(e,t,n){new T(e,n,D.notInstanceOf,!0).to.not.be.instanceOf(t)},D.include=function(e,t,n){new T(e,n,D.include,!0).include(t)},D.notInclude=function(e,t,n){new T(e,n,D.notInclude,!0).not.include(t)},D.deepInclude=function(e,t,n){new T(e,n,D.deepInclude,!0).deep.include(t)},D.notDeepInclude=function(e,t,n){new T(e,n,D.notDeepInclude,!0).not.deep.include(t)},D.nestedInclude=function(e,t,n){new T(e,n,D.nestedInclude,!0).nested.include(t)},D.notNestedInclude=function(e,t,n){new T(e,n,D.notNestedInclude,!0).not.nested.include(t)},D.deepNestedInclude=function(e,t,n){new T(e,n,D.deepNestedInclude,!0).deep.nested.include(t)},D.notDeepNestedInclude=function(e,t,n){new T(e,n,D.notDeepNestedInclude,!0).not.deep.nested.include(t)},D.ownInclude=function(e,t,n){new T(e,n,D.ownInclude,!0).own.include(t)},D.notOwnInclude=function(e,t,n){new T(e,n,D.notOwnInclude,!0).not.own.include(t)},D.deepOwnInclude=function(e,t,n){new T(e,n,D.deepOwnInclude,!0).deep.own.include(t)},D.notDeepOwnInclude=function(e,t,n){new T(e,n,D.notDeepOwnInclude,!0).not.deep.own.include(t)},D.match=function(e,t,n){new T(e,n,D.match,!0).to.match(t)},D.notMatch=function(e,t,n){new T(e,n,D.notMatch,!0).to.not.match(t)},D.property=function(e,t,n){new T(e,n,D.property,!0).to.have.property(t)},D.notProperty=function(e,t,n){new T(e,n,D.notProperty,!0).to.not.have.property(t)},D.propertyVal=function(e,t,n,r){new T(e,r,D.propertyVal,!0).to.have.property(t,n)},D.notPropertyVal=function(e,t,n,r){new T(e,r,D.notPropertyVal,!0).to.not.have.property(t,n)},D.deepPropertyVal=function(e,t,n,r){new T(e,r,D.deepPropertyVal,!0).to.have.deep.property(t,n)},D.notDeepPropertyVal=function(e,t,n,r){new T(e,r,D.notDeepPropertyVal,!0).to.not.have.deep.property(t,n)},D.ownProperty=function(e,t,n){new T(e,n,D.ownProperty,!0).to.have.own.property(t)},D.notOwnProperty=function(e,t,n){new T(e,n,D.notOwnProperty,!0).to.not.have.own.property(t)},D.ownPropertyVal=function(e,t,n,r){new T(e,r,D.ownPropertyVal,!0).to.have.own.property(t,n)},D.notOwnPropertyVal=function(e,t,n,r){new T(e,r,D.notOwnPropertyVal,!0).to.not.have.own.property(t,n)},D.deepOwnPropertyVal=function(e,t,n,r){new T(e,r,D.deepOwnPropertyVal,!0).to.have.deep.own.property(t,n)},D.notDeepOwnPropertyVal=function(e,t,n,r){new T(e,r,D.notDeepOwnPropertyVal,!0).to.not.have.deep.own.property(t,n)},D.nestedProperty=function(e,t,n){new T(e,n,D.nestedProperty,!0).to.have.nested.property(t)},D.notNestedProperty=function(e,t,n){new T(e,n,D.notNestedProperty,!0).to.not.have.nested.property(t)},D.nestedPropertyVal=function(e,t,n,r){new T(e,r,D.nestedPropertyVal,!0).to.have.nested.property(t,n)},D.notNestedPropertyVal=function(e,t,n,r){new T(e,r,D.notNestedPropertyVal,!0).to.not.have.nested.property(t,n)},D.deepNestedPropertyVal=function(e,t,n,r){new T(e,r,D.deepNestedPropertyVal,!0).to.have.deep.nested.property(t,n)},D.notDeepNestedPropertyVal=function(e,t,n,r){new T(e,r,D.notDeepNestedPropertyVal,!0).to.not.have.deep.nested.property(t,n)},D.lengthOf=function(e,t,n){new T(e,n,D.lengthOf,!0).to.have.lengthOf(t)},D.hasAnyKeys=function(e,t,n){new T(e,n,D.hasAnyKeys,!0).to.have.any.keys(t)},D.hasAllKeys=function(e,t,n){new T(e,n,D.hasAllKeys,!0).to.have.all.keys(t)},D.containsAllKeys=function(e,t,n){new T(e,n,D.containsAllKeys,!0).to.contain.all.keys(t)},D.doesNotHaveAnyKeys=function(e,t,n){new T(e,n,D.doesNotHaveAnyKeys,!0).to.not.have.any.keys(t)},D.doesNotHaveAllKeys=function(e,t,n){new T(e,n,D.doesNotHaveAllKeys,!0).to.not.have.all.keys(t)},D.hasAnyDeepKeys=function(e,t,n){new T(e,n,D.hasAnyDeepKeys,!0).to.have.any.deep.keys(t)},D.hasAllDeepKeys=function(e,t,n){new T(e,n,D.hasAllDeepKeys,!0).to.have.all.deep.keys(t)},D.containsAllDeepKeys=function(e,t,n){new T(e,n,D.containsAllDeepKeys,!0).to.contain.all.deep.keys(t)},D.doesNotHaveAnyDeepKeys=function(e,t,n){new T(e,n,D.doesNotHaveAnyDeepKeys,!0).to.not.have.any.deep.keys(t)},D.doesNotHaveAllDeepKeys=function(e,t,n){new T(e,n,D.doesNotHaveAllDeepKeys,!0).to.not.have.all.deep.keys(t)},D.throws=function(e,t,n,r){return(typeof t==`string`||t instanceof RegExp)&&(n=t,t=null),x(new T(e,r,D.throws,!0).to.throw(t,n),`object`)},D.doesNotThrow=function(e,t,n,r){(typeof t==`string`||t instanceof RegExp)&&(n=t,t=null),new T(e,r,D.doesNotThrow,!0).to.not.throw(t,n)},D.operator=function(e,t,n,r){let i;switch(t){case`==`:i=e==n;break;case`===`:i=e===n;break;case`>`:i=e>n;break;case`>=`:i=e>=n;break;case`<`:i=e<n;break;case`<=`:i=e<=n;break;case`!=`:i=e!=n;break;case`!==`:i=e!==n;break;default:throw r&&=r+`: `,new C(r+`Invalid operator "`+t+`"`,void 0,D.operator)}let a=new T(i,r,D.operator,!0);a.assert(!0===x(a,`object`),`expected `+w(e)+` to be `+t+` `+w(n),`expected `+w(e)+` to not be `+t+` `+w(n))},D.closeTo=function(e,t,n,r){new T(e,r,D.closeTo,!0).to.be.closeTo(t,n)},D.approximately=function(e,t,n,r){new T(e,r,D.approximately,!0).to.be.approximately(t,n)},D.sameMembers=function(e,t,n){new T(e,n,D.sameMembers,!0).to.have.same.members(t)},D.notSameMembers=function(e,t,n){new T(e,n,D.notSameMembers,!0).to.not.have.same.members(t)},D.sameDeepMembers=function(e,t,n){new T(e,n,D.sameDeepMembers,!0).to.have.same.deep.members(t)},D.notSameDeepMembers=function(e,t,n){new T(e,n,D.notSameDeepMembers,!0).to.not.have.same.deep.members(t)},D.sameOrderedMembers=function(e,t,n){new T(e,n,D.sameOrderedMembers,!0).to.have.same.ordered.members(t)},D.notSameOrderedMembers=function(e,t,n){new T(e,n,D.notSameOrderedMembers,!0).to.not.have.same.ordered.members(t)},D.sameDeepOrderedMembers=function(e,t,n){new T(e,n,D.sameDeepOrderedMembers,!0).to.have.same.deep.ordered.members(t)},D.notSameDeepOrderedMembers=function(e,t,n){new T(e,n,D.notSameDeepOrderedMembers,!0).to.not.have.same.deep.ordered.members(t)},D.includeMembers=function(e,t,n){new T(e,n,D.includeMembers,!0).to.include.members(t)},D.notIncludeMembers=function(e,t,n){new T(e,n,D.notIncludeMembers,!0).to.not.include.members(t)},D.includeDeepMembers=function(e,t,n){new T(e,n,D.includeDeepMembers,!0).to.include.deep.members(t)},D.notIncludeDeepMembers=function(e,t,n){new T(e,n,D.notIncludeDeepMembers,!0).to.not.include.deep.members(t)},D.includeOrderedMembers=function(e,t,n){new T(e,n,D.includeOrderedMembers,!0).to.include.ordered.members(t)},D.notIncludeOrderedMembers=function(e,t,n){new T(e,n,D.notIncludeOrderedMembers,!0).to.not.include.ordered.members(t)},D.includeDeepOrderedMembers=function(e,t,n){new T(e,n,D.includeDeepOrderedMembers,!0).to.include.deep.ordered.members(t)},D.notIncludeDeepOrderedMembers=function(e,t,n){new T(e,n,D.notIncludeDeepOrderedMembers,!0).to.not.include.deep.ordered.members(t)},D.oneOf=function(e,t,n){new T(e,n,D.oneOf,!0).to.be.oneOf(t)},D.isIterable=function(e,t){if(e==null||typeof e[Symbol.iterator]!=`function`)throw t=t?`${t} expected ${w(e)} to be an iterable`:`expected ${w(e)} to be an iterable`,new C(t,void 0,D.isIterable)},D.changes=function(e,t,n,r){arguments.length===3&&typeof t==`function`&&(r=n,n=null),new T(e,r,D.changes,!0).to.change(t,n)},D.changesBy=function(e,t,n,r,i){if(arguments.length===4&&typeof t==`function`){let e=r;r=n,i=e}else arguments.length===3&&(r=n,n=null);new T(e,i,D.changesBy,!0).to.change(t,n).by(r)},D.doesNotChange=function(e,t,n,r){return arguments.length===3&&typeof t==`function`&&(r=n,n=null),new T(e,r,D.doesNotChange,!0).to.not.change(t,n)},D.changesButNotBy=function(e,t,n,r,i){if(arguments.length===4&&typeof t==`function`){let e=r;r=n,i=e}else arguments.length===3&&(r=n,n=null);new T(e,i,D.changesButNotBy,!0).to.change(t,n).but.not.by(r)},D.increases=function(e,t,n,r){return arguments.length===3&&typeof t==`function`&&(r=n,n=null),new T(e,r,D.increases,!0).to.increase(t,n)},D.increasesBy=function(e,t,n,r,i){if(arguments.length===4&&typeof t==`function`){let e=r;r=n,i=e}else arguments.length===3&&(r=n,n=null);new T(e,i,D.increasesBy,!0).to.increase(t,n).by(r)},D.doesNotIncrease=function(e,t,n,r){return arguments.length===3&&typeof t==`function`&&(r=n,n=null),new T(e,r,D.doesNotIncrease,!0).to.not.increase(t,n)},D.increasesButNotBy=function(e,t,n,r,i){if(arguments.length===4&&typeof t==`function`){let e=r;r=n,i=e}else arguments.length===3&&(r=n,n=null);new T(e,i,D.increasesButNotBy,!0).to.increase(t,n).but.not.by(r)},D.decreases=function(e,t,n,r){return arguments.length===3&&typeof t==`function`&&(r=n,n=null),new T(e,r,D.decreases,!0).to.decrease(t,n)},D.decreasesBy=function(e,t,n,r,i){if(arguments.length===4&&typeof t==`function`){let e=r;r=n,i=e}else arguments.length===3&&(r=n,n=null);new T(e,i,D.decreasesBy,!0).to.decrease(t,n).by(r)},D.doesNotDecrease=function(e,t,n,r){return arguments.length===3&&typeof t==`function`&&(r=n,n=null),new T(e,r,D.doesNotDecrease,!0).to.not.decrease(t,n)},D.doesNotDecreaseBy=function(e,t,n,r,i){if(arguments.length===4&&typeof t==`function`){let e=r;r=n,i=e}else arguments.length===3&&(r=n,n=null);return new T(e,i,D.doesNotDecreaseBy,!0).to.not.decrease(t,n).by(r)},D.decreasesButNotBy=function(e,t,n,r,i){if(arguments.length===4&&typeof t==`function`){let e=r;r=n,i=e}else arguments.length===3&&(r=n,n=null);new T(e,i,D.decreasesButNotBy,!0).to.decrease(t,n).but.not.by(r)},D.ifError=function(e){if(e)throw e},D.isExtensible=function(e,t){new T(e,t,D.isExtensible,!0).to.be.extensible},D.isNotExtensible=function(e,t){new T(e,t,D.isNotExtensible,!0).to.not.be.extensible},D.isSealed=function(e,t){new T(e,t,D.isSealed,!0).to.be.sealed},D.isNotSealed=function(e,t){new T(e,t,D.isNotSealed,!0).to.not.be.sealed},D.isFrozen=function(e,t){new T(e,t,D.isFrozen,!0).to.be.frozen},D.isNotFrozen=function(e,t){new T(e,t,D.isNotFrozen,!0).to.not.be.frozen},D.isEmpty=function(e,t){new T(e,t,D.isEmpty,!0).to.be.empty},D.isNotEmpty=function(e,t){new T(e,t,D.isNotEmpty,!0).to.not.be.empty},D.containsSubset=function(e,t,n){new T(e,n).to.containSubset(t)},D.doesNotContainSubset=function(e,t,n){new T(e,n).to.not.containSubset(t)};for(let[e,t]of[[`isOk`,`ok`],[`isNotOk`,`notOk`],[`throws`,`throw`],[`throws`,`Throw`],[`isExtensible`,`extensible`],[`isNotExtensible`,`notExtensible`],[`isSealed`,`sealed`],[`isNotSealed`,`notSealed`],[`isFrozen`,`frozen`],[`isNotFrozen`,`notFrozen`],[`isEmpty`,`empty`],[`isNotEmpty`,`notEmpty`],[`isCallable`,`isFunction`],[`isNotCallable`,`isNotFunction`],[`containsSubset`,`containSubset`]])D[t]=D[e];var om=[];function sm(e){let t={use:sm,AssertionError:C,util:nc,config:fu,expect:tm,assert:D,Assertion:T,...nm};return~om.indexOf(e)||(e(t,nc),om.push(e)),t}b(sm,`use`);var cm=Symbol.for(`matchers-object`),lm=Symbol.for(`$$jest-matchers-object`),um=Symbol.for(`expect-global`),dm=Symbol.for(`asymmetric-matchers-object`),fm=_.green,pm=_.red,mm=_.inverse,hm=_.bold,gm=_.dim;function _m(e,t=`received`,n=`expected`,r={}){let{comment:i=``,isDirectExpectCall:a=!1,isNot:o=!1,promise:s=``,secondArgument:c=``,expectedColor:l=fm,receivedColor:u=pm,secondArgumentColor:d=fm}=r,f=``,p=`expect`;return!a&&t!==``&&(f+=gm(`${p}(`)+u(t),p=`)`),s!==``&&(f+=gm(`${p}.`)+s,p=``),o&&(f+=`${gm(`${p}.`)}not`,p=``),e.includes(`.`)?p+=e:(f+=gm(`${p}.`)+e,p=``),n===``?p+=`()`:(f+=gm(`${p}(`)+l(n),c&&(f+=gm(`, `)+d(c)),p=`)`),i!==``&&(p+=` // ${i}`),p!==``&&(f+=gm(p)),f}var vm=`·`;function ym(e){return e.replace(/\s+$/gm,e=>vm.repeat(e.length))}function bm(e){return pm(ym(wr(e)))}function xm(e){return fm(ym(wr(e)))}function Sm(){return{EXPECTED_COLOR:fm,RECEIVED_COLOR:pm,INVERTED_COLOR:mm,BOLD_WEIGHT:hm,DIM_COLOR:gm,diff:ho,matcherHint:_m,printReceived:bm,printExpected:xm,printDiffOrStringify:To,printWithType:Cm}}function Cm(e,t,n){let r=ri(t);return(r!==`null`&&r!==`undefined`?`${e} has type:  ${r}
`:``)+`${e} has value: ${n(t)}`}function wm(){return globalThis[lm].customEqualityTesters}function O(e,t,n,r){return n||=[],th(e,t,[],[],n,r?ah:ih)}function Tm(e){return!!e&&typeof e==`object`&&`asymmetricMatch`in e&&oh(`Function`,e.asymmetricMatch)}function Em(e,t,n){let r=Tm(e),i=Tm(t);if(r&&i)return;let a=n.filter(e=>!(e===xh||bh.has(e)));if(r)return e.asymmetricMatch(t,a);if(i)return t.asymmetricMatch(e,a)}function eh(e){if(typeof Error.isError==`function`)return Error.isError(e);switch(Object.prototype.toString.call(e)){case`[object Error]`:case`[object Exception]`:case`[object DOMException]`:return!0;default:return e instanceof Error}}function th(e,t,n,r,i,a){let o=!0,s=Em(e,t,i);if(s!==void 0)return s;let c={equals:O};for(let n=0;n<i.length;n++){let r=i[n].call(c,e,t,i);if(r!==void 0)return r}if(typeof URL==`function`&&e instanceof URL&&t instanceof URL)return e.href===t.href;if(Object.is(e,t))return!0;if(e===null||t===null)return e===t;let l=Object.prototype.toString.call(e);if(l!==Object.prototype.toString.call(t))return!1;switch(l){case`[object Boolean]`:case`[object String]`:case`[object Number]`:return typeof e==typeof t?typeof e!=`object`&&typeof t!=`object`?Object.is(e,t):Object.is(e.valueOf(),t.valueOf()):!1;case`[object Date]`:{let n=+e,r=+t;return n===r||Number.isNaN(n)&&Number.isNaN(r)}case`[object RegExp]`:return e.source===t.source&&e.flags===t.flags;case`[object Temporal.Instant]`:case`[object Temporal.ZonedDateTime]`:case`[object Temporal.PlainDateTime]`:case`[object Temporal.PlainDate]`:case`[object Temporal.PlainTime]`:case`[object Temporal.PlainYearMonth]`:case`[object Temporal.PlainMonthDay]`:return e.equals(t);case`[object Temporal.Duration]`:return e.toString()===t.toString()}if(typeof e!=`object`||typeof t!=`object`)return!1;if(sh(e)&&sh(t))return e.isEqualNode(t);let u=n.length;for(;u--;)if(n[u]===e)return r[u]===t;else if(r[u]===t)return!1;if(n.push(e),r.push(t),l===`[object Array]`&&e.length!==t.length)return!1;if(eh(e)&&eh(t))try{return nh(e,t,n,r,i,a)}finally{n.pop(),r.pop()}let d=rh(e,a),f,p=d.length;if(rh(t,a).length!==p)return!1;for(;p--;)if(f=d[p],!(o=a(t,f)&&th(e[f],t[f],n,r,i,a)))return!1;return n.pop(),r.pop(),o}function nh(e,t,n,r,i,a){let o=Object.prototype.toString.call(e)===Object.prototype.toString.call(t)&&e.name===t.name&&e.message===t.message;return t.cause!==void 0&&(o&&=th(e.cause,t.cause,n,r,i,a)),e instanceof AggregateError&&t instanceof AggregateError&&(o&&=th(e.errors,t.errors,n,r,i,a)),o&&=th({...e},{...t},n,r,i,a)}function rh(e,t){let n=[];for(let r in e)t(e,r)&&n.push(r);for(let t of Object.getOwnPropertySymbols(e))Object.getOwnPropertyDescriptor(e,t).enumerable&&n.push(t);return n}function ih(e,t){return ah(e,t)&&e[t]!==void 0}function ah(e,t){return Object.hasOwn(e,t)}function oh(e,t){return Object.prototype.toString.apply(t)===`[object ${e}]`}function sh(e){return typeof e==`object`&&!!e&&`nodeType`in e&&typeof e.nodeType==`number`&&`nodeName`in e&&typeof e.nodeName==`string`&&`isEqualNode`in e&&typeof e.isEqualNode==`function`}var ch=`@@__IMMUTABLE_KEYED__@@`,lh=`@@__IMMUTABLE_SET__@@`,uh=`@@__IMMUTABLE_LIST__@@`,dh=`@@__IMMUTABLE_ORDERED__@@`,fh=`@@__IMMUTABLE_RECORD__@@`;function ph(e){return typeof e==`object`&&!!e&&!Array.isArray(e)}var mh=Symbol.iterator;function hh(e){return!!(e!=null&&e[mh])}function gh(e){return ArrayBuffer.isView(e)}function _h(e){return Object.keys(e).slice(e.length).map(t=>[t,Reflect.get(e,t)])}function vh(e,t,n=[],r=[],i=[]){if(typeof e!=`object`||typeof t!=`object`||Array.isArray(e)||Array.isArray(t)||!hh(e)||!hh(t))return;if(e.constructor!==t.constructor)return!1;let a=r.length;for(;a--;)if(r[a]===e)return i[a]===t;r.push(e),i.push(t);let o=[...n.filter(e=>e!==vh),function(e,t){return vh(e,t,[...n],[...r],[...i])}];if(e.size!==void 0){if(e.size!==t.size)return!1;if(oh(`Set`,e)||function(e){return!!(e&&e[lh]&&!e[dh])}(e)){let n=!0;for(let r of e)if(!t.has(r)){let e=!1;for(let n of t)O(r,n,o)===!0&&(e=!0);if(e===!1){n=!1;break}}return r.pop(),i.pop(),n}if(oh(`Map`,e)||function(e){return!!(e&&e[ch]&&!e[dh])}(e)){let n=!0;for(let r of e)if(!t.has(r[0])||!O(r[1],t.get(r[0]),o)){let e=!1;for(let n of t){let t=O(r[0],n[0],o),i=!1;t===!0&&(i=O(r[1],n[1],o)),i===!0&&(e=!0)}if(e===!1){n=!1;break}}return r.pop(),i.pop(),n}}if(gh(e)&&gh(t)){if(e.length!==t.length)return!1;for(let n=0;n<e.length;n++)if(!Object.is(e[n],t[n])&&!O(e[n],t[n],o))return!1;return O(_h(e),_h(t),o)?(r.pop(),i.pop(),!0):!1}let s=t[mh]();for(let t of e){let e=s.next();if(e.done||!O(t,e.value,o))return!1}return!s.next().done||!(e&&ph(e)&&e[uh])&&!(e&&ph(e)&&e[ch]&&e[dh])&&!(e&&ph(e)&&e[lh]&&e[dh])&&!(e&&ph(e)&&e[fh])&&!O(Object.entries(e),Object.entries(t),o)?!1:(r.pop(),i.pop(),!0)}function yh(e,t){return!e||typeof e!=`object`||e===Object.prototype?!1:Object.hasOwn(e,t)||yh(Object.getPrototypeOf(e),t)}var bh=new WeakSet;function xh(e,t,n=[]){let r=n.filter(e=>e!==xh),i=(e=new WeakMap)=>function(e){return bh.add(e),e}((t,n)=>{if(ni(n)&&!eh(n)&&!Array.isArray(n)&&!(n instanceof Date)&&!(n instanceof Set)&&!(n instanceof Map))return Object.keys(n).every(a=>{if(n[a]!=null&&typeof n[a]==`object`){if(e.has(n[a]))return O(t[a],n[a],r);e.set(n[a],!0)}let o=t!=null&&yh(t,a)&&O(t[a],n[a],[...r,i(e)]);return e.delete(n[a]),o})});return i()(e,t)}function Sh(e,t){if(e!=null&&t!=null&&e.constructor!==t.constructor)return!1}function Ch(e,t){let n=e,r=t;if(!(e instanceof DataView&&t instanceof DataView)){if(!(e instanceof ArrayBuffer)||!(t instanceof ArrayBuffer))return;try{n=new DataView(e),r=new DataView(t)}catch{return}}if(n.byteLength!==r.byteLength)return!1;for(let e=0;e<n.byteLength;e++)if(n.getUint8(e)!==r.getUint8(e))return!1;return!0}function wh(e,t,n=[]){if(!Array.isArray(e)||!Array.isArray(t))return;let r=Object.keys(e),i=Object.keys(t);return O(e,t,n.filter(e=>e!==wh),!0)&&O(r,i)}function Th(e,t=`#{this}`,n=`#{exp}`){let r=`expected ${t} to be ${n} // Object.is equality`;return[`toStrictEqual`,`toEqual`].includes(e)?`${r}

If it should pass with deep equality, replace "toBe" with "${e}"

Expected: ${t}
Received: serializes to the same string
`:r}function Eh(e,t){return`${t} ${e}${t===1?``:`s`}`}function eg(e){return[...Object.keys(e),...Object.getOwnPropertySymbols(e).filter(t=>Object.getOwnPropertyDescriptor(e,t)?.enumerable)]}function tg(e,t,n){let r=0,i=(e=new WeakMap)=>(t,a)=>{if(Array.isArray(t)){if(Array.isArray(a)&&a.length===t.length)return a.map((n,r)=>i(e)(t[r],n))}else if(t instanceof Date)return t;else if(ni(t)&&ni(a)){if(O(t,a,[...n,vh,xh]))return a;let o={};e.set(t,o),typeof t.constructor==`function`&&typeof t.constructor.name==`string`&&Object.defineProperty(o,"constructor",{enumerable:!1,value:t.constructor});for(let n of eg(t))yh(a,n)?o[n]=e.has(t[n])?e.get(t[n]):i(e)(t[n],a[n]):e.has(t[n])||(r+=1,ni(t[n])&&(r+=eg(t[n]).length),i(e)(t[n],a[n]));if(eg(o).length>0)return o}return t};return{subset:i()(e,t),stripped:r}}function ng(e){return!!e&&(typeof e==`object`||typeof e==`function`)&&e[`~standard`]&&typeof e[`~standard`].validate==`function`}if(!Object.hasOwn(globalThis,cm)){let e=new WeakMap,t=Object.create(null),n=[],r=Object.create(null);Object.defineProperty(globalThis,cm,{configurable:!0,get:()=>e}),Object.defineProperty(globalThis,lm,{configurable:!0,get:()=>({state:e.get(globalThis[um]),matchers:t,customEqualityTesters:n})}),Object.defineProperty(globalThis,dm,{configurable:!0,get:()=>r})}function rg(e){return globalThis[cm].get(e)}var ig=class{sample;inverse;$$typeof=Symbol.for(`jest.asymmetricMatcher`);constructor(e,t=!1){this.sample=e,this.inverse=t}getMatcherContext(e){return{...rg(e||globalThis[um]),equals:O,isNot:this.inverse,customTesters:wm(),utils:{...Sm(),diff:ho,stringify:wr,iterableEquality:vh,subsetEquality:xh}}}};ig.prototype[Symbol.for(`chai/inspect`)]=function(e){let t=wr(this,e.depth,{min:!0});return t.length<=e.truncate?t:`${this.toString()}{…}`};var ag=class extends ig{constructor(e,t=!1){if(!oh(`String`,e))throw Error(`Expected is not a string`);super(e,t)}asymmetricMatch(e){let t=oh(`String`,e)&&e.includes(this.sample);return this.inverse?!t:t}toString(){return`String${this.inverse?`Not`:``}Containing`}getExpectedType(){return`string`}},og=class extends ig{asymmetricMatch(e){return e!=null}toString(){return`Anything`}toAsymmetricMatcher(){return`Anything`}},sg=class extends ig{constructor(e,t=!1){super(e,t)}getPrototype(e){return Object.getPrototypeOf?Object.getPrototypeOf(e):e.constructor.prototype===e?null:e.constructor.prototype}hasProperty(e,t){return e?Object.hasOwn(e,t)?!0:this.hasProperty(this.getPrototype(e),t):!1}getProperties(e){return[...Object.keys(e),...Object.getOwnPropertySymbols(e).filter(t=>Object.getOwnPropertyDescriptor(e,t)?.enumerable)]}asymmetricMatch(e,t){if(typeof this.sample!=`object`)throw TypeError(`You must provide an object to ${this.toString()}, not '${typeof this.sample}'.`);let n=!0,r=this.getProperties(this.sample);for(let i of r)if(!this.hasProperty(e,i)||!O(this.sample[i],e[i],t)){n=!1;break}return this.inverse?!n:n}toString(){return`Object${this.inverse?`Not`:``}Containing`}getExpectedType(){return`object`}},cg=class extends ig{constructor(e,t=!1){super(e,t)}asymmetricMatch(e,t){if(!Array.isArray(this.sample))throw TypeError(`You must provide an array to ${this.toString()}, not '${typeof this.sample}'.`);let n=this.sample.length===0||Array.isArray(e)&&this.sample.every(n=>e.some(e=>O(n,e,t)));return this.inverse?!n:n}toString(){return`Array${this.inverse?`Not`:``}Containing`}getExpectedType(){return`array`}},lg=class extends ig{constructor(e){if(e===void 0)throw TypeError(`any() expects to be passed a constructor function. Please pass one or use anything() to match any object.`);super(e)}fnNameFor(e){if(e.name)return e.name;let t=Function.prototype.toString.call(e).match(/^(?:async)?\s*function\s*(?:\*\s*)?([\w$]+)\s*\(/);return t?t[1]:`<anonymous>`}asymmetricMatch(e){return this.sample===String?typeof e==`string`||e instanceof String:this.sample===Number?typeof e==`number`||e instanceof Number:this.sample===Function?typeof e==`function`||typeof e==`function`:this.sample===Boolean?typeof e==`boolean`||e instanceof Boolean:this.sample===BigInt?typeof e==`bigint`||e instanceof BigInt:this.sample===Symbol?typeof e==`symbol`||e instanceof Symbol:this.sample===Object?typeof e==`object`:e instanceof this.sample}toString(){return`Any`}getExpectedType(){return this.sample===String?`string`:this.sample===Number?`number`:this.sample===Function?`function`:this.sample===Object?`object`:this.sample===Boolean?`boolean`:this.fnNameFor(this.sample)}toAsymmetricMatcher(){return`Any<${this.fnNameFor(this.sample)}>`}},ug=class extends ig{constructor(e,t=!1){if(!oh(`String`,e)&&!oh(`RegExp`,e))throw Error(`Expected is not a String or a RegExp`);super(new RegExp(e),t)}asymmetricMatch(e){let t=oh(`String`,e)&&this.sample.test(e);return this.inverse?!t:t}toString(){return`String${this.inverse?`Not`:``}Matching`}getExpectedType(){return`string`}},dg=class extends ig{precision;constructor(e,t=2,n=!1){if(!oh(`Number`,e))throw Error(`Expected is not a Number`);if(!oh(`Number`,t))throw Error(`Precision is not a Number`);super(e),this.inverse=n,this.precision=t}asymmetricMatch(e){if(!oh(`Number`,e))return!1;let t=!1;return t=e===1/0&&this.sample===1/0||e===-1/0&&this.sample===-1/0||Math.abs(this.sample-e)<10**-this.precision/2,this.inverse?!t:t}toString(){return`Number${this.inverse?`Not`:``}CloseTo`}getExpectedType(){return`number`}toAsymmetricMatcher(){return[this.toString(),this.sample,`(${Eh(`digit`,this.precision)})`].join(` `)}},fg=class extends ig{result;constructor(e,t=!1){if(!ng(e))throw TypeError(`SchemaMatching expected to receive a Standard Schema.`);super(e,t)}asymmetricMatch(e){let t=this.sample[`~standard`].validate(e);if(t instanceof Promise)throw TypeError(`Async schema validation is not supported in asymmetric matchers.`);this.result=t;let n=!this.result.issues||this.result.issues.length===0;return this.inverse?!n:n}toString(){return`Schema${this.inverse?`Not`:``}Matching`}getExpectedType(){return`object`}toAsymmetricMatcher(){let{utils:e}=this.getMatcherContext();return(this.result?.issues||[]).length>0?`${this.toString()} ${e.stringify(this.result,void 0,{printBasicPrototype:!1})}`:this.toString()}},pg=(e,t)=>{t.addMethod(e.expect,`anything`,()=>new og),t.addMethod(e.expect,`any`,e=>new lg(e)),t.addMethod(e.expect,`stringContaining`,e=>new ag(e)),t.addMethod(e.expect,`objectContaining`,e=>new sg(e)),t.addMethod(e.expect,`arrayContaining`,e=>new cg(e)),t.addMethod(e.expect,`stringMatching`,e=>new ug(e)),t.addMethod(e.expect,`closeTo`,(e,t)=>new dg(e,t)),t.addMethod(e.expect,`schemaMatching`,e=>new fg(e)),e.expect.not={stringContaining:e=>new ag(e,!0),objectContaining:e=>new sg(e,!0),arrayContaining:e=>new cg(e,!0),stringMatching:e=>new ug(e,!0),closeTo:(e,t)=>new dg(e,t,!0),schemaMatching:e=>new fg(e,!0)}};function mg(e,t,n){let r=e.flag(t,`soft`)?`.soft`:``,i=e.flag(t,`negate`)?`not.`:``,a=`${e.flag(t,`_name`)}(${n?`expected`:``})`,o=e.flag(t,`promise`);return`expect${r}(actual)${o?`.${o}`:``}.${i}${a}`}function hg(e,t,n,r,i){let a=e;if(a&&t instanceof Promise){t=t.finally(()=>{if(!a.promises)return;let e=a.promises.indexOf(t);e!==-1&&a.promises.splice(e,1)}),a.promises||=[],i&&(t=t.then(ci,e=>{gg(a,e)})),a.promises.push(t);let e=!1;return a.onFinished??=[],a.onFinished.push(()=>{if(!e){let e=Error(`Promise returned by \`${n}\` was not awaited. This assertion is asynchronous and must be awaited; otherwise, it is not guaranteed to complete before the test finishes:

await ${n}
`);throw r.stack&&(e.stack=r.stack.replace(r.message,e.message)),e}}),{then(n,r){return e=!0,t.then(n,r)},catch(n){return e=!0,t.catch(n)},finally(n){return e=!0,t.finally(n)},[Symbol.toStringTag]:`Promise`}}return t}function gg(e,t){e.result||={state:`fail`},e.result.state=`fail`,e.result.errors||=[],e.result.errors.push(Cs(t))}function _g(e,t,n){return function(...r){if(t!==`withTest`&&e.flag(this,`_name`,t),!e.flag(this,`soft`)||e.flag(this,`promise`))try{return n.apply(this,r)}finally{}let i=e.flag(this,`vitest-test`);if(!i)throw Error(`expect.soft() can only be used inside a test`);try{let e=n.apply(this,r);return e&&typeof e==`object`&&typeof e.then==`function`?e.then(ci,e=>{gg(i,e)}):e}catch(e){gg(i,e)}}}var vg=(e,t)=>{let{AssertionError:n}=e,r=wm();function i(n,r){let i=n=>{let i=_g(t,n,r);t.addMethod(e.Assertion.prototype,n,i),t.addMethod(globalThis[lm].matchers,n,i)};Array.isArray(n)?n.forEach(e=>i(e)):i(n)}[`throw`,`throws`,`Throw`].forEach(r=>{t.overwriteMethod(e.Assertion.prototype,r,e=>function(...r){let i=t.flag(this,`promise`),a=t.flag(this,`object`),o=t.flag(this,`negate`);if(i===`rejects`)t.flag(this,`object`,()=>{throw a});else if(i===`resolves`&&typeof a!=`function`){if(o)return;{let e=t.flag(this,`message`)||`expected promise to throw an error, but it didn't`;throw new n(e,{showDiff:!1},t.flag(this,`ssfi`))}}e.apply(this,r)})}),i(`withTest`,function(e){return t.flag(this,`vitest-test`,e),this}),i(`toEqual`,function(e){let n=t.flag(this,`object`),i=O(n,e,[...r,vh]);return this.assert(i,`expected #{this} to deeply equal #{exp}`,`expected #{this} to not deeply equal #{exp}`,e,n)}),i(`toStrictEqual`,function(e){let n=t.flag(this,`object`),i=O(n,e,[...r,vh,Sh,wh,Ch],!0);return this.assert(i,`expected #{this} to strictly equal #{exp}`,`expected #{this} to not strictly equal #{exp}`,e,n)}),i(`toBe`,function(e){let t=this._obj,n=Object.is(t,e),i=``;return n||(O(t,e,[...r,vh,Sh,wh,Ch],!0)?i=`toStrictEqual`:O(t,e,[...r,vh])&&(i=`toEqual`)),this.assert(n,Th(i),`expected #{this} not to be #{exp} // Object.is equality`,e,t)}),i(`toMatchObject`,function(e){let i=this._obj,a=O(i,e,[...r,vh,xh]),o=t.flag(this,`negate`),{subset:s,stripped:c}=tg(i,e,r);if(a&&o||!a&&!o){let r=t.getMessage(this,[a,`expected #{this} to match object #{exp}`,`expected #{this} to not match object #{exp}`,e,s,!1]),i=c===0?r:`${r}
(${c} matching ${c===1?`property`:`properties`} omitted from actual)`;throw new n(i,{showDiff:!0,expected:e,actual:s})}}),i(`toMatch`,function(e){let t=this._obj;if(typeof t!=`string`)throw TypeError(`.toMatch() expects to receive a string, but got ${typeof t}`);return this.assert(typeof e==`string`?t.includes(e):t.match(e),`expected #{this} to match #{exp}`,`expected #{this} not to match #{exp}`,e,t)}),i(`toContain`,function(e){let n=this._obj;if(typeof Node<`u`&&n instanceof Node){if(!(e instanceof Node))throw TypeError(`toContain() expected a DOM node as the argument, but got ${typeof e}`);return this.assert(n.contains(e),`expected #{this} to contain element #{exp}`,`expected #{this} not to contain element #{exp}`,e,n)}if(typeof DOMTokenList<`u`&&n instanceof DOMTokenList){ti(e,`class name`,[`string`]);let r=t.flag(this,`negate`)?n.value.replace(e,``).trim():`${n.value} ${e}`;return this.assert(n.contains(e),`expected "${n.value}" to contain "${e}"`,`expected "${n.value}" not to contain "${e}"`,r,n.value)}return typeof n==`string`&&typeof e==`string`?this.assert(n.includes(e),`expected #{this} to contain #{exp}`,`expected #{this} not to contain #{exp}`,e,n):(n!=null&&typeof n!=`string`&&t.flag(this,`object`,Array.from(n)),this.contain(e))}),i(`toContainEqual`,function(e){let n=t.flag(this,`object`),i=Array.from(n).findIndex(t=>O(t,e,[...r,vh]));this.assert(i!==-1,`expected #{this} to deep equally contain #{exp}`,`expected #{this} to not deep equally contain #{exp}`,e)}),i(`toBeTruthy`,function(){let e=t.flag(this,`object`);this.assert(!!e,`expected #{this} to be truthy`,`expected #{this} to not be truthy`,!0,e)}),i(`toBeFalsy`,function(){let e=t.flag(this,`object`);this.assert(!e,`expected #{this} to be falsy`,`expected #{this} to not be falsy`,!1,e)}),i(`toBeGreaterThan`,function(e){let t=this._obj;return ti(t,`actual`,[`number`,`bigint`]),ti(e,`expected`,[`number`,`bigint`]),this.assert(t>e,`expected ${t} to be greater than ${e}`,`expected ${t} to be not greater than ${e}`,e,t,!1)}),i(`toBeGreaterThanOrEqual`,function(e){let t=this._obj;return ti(t,`actual`,[`number`,`bigint`]),ti(e,`expected`,[`number`,`bigint`]),this.assert(t>=e,`expected ${t} to be greater than or equal to ${e}`,`expected ${t} to be not greater than or equal to ${e}`,e,t,!1)}),i(`toBeLessThan`,function(e){let t=this._obj;return ti(t,`actual`,[`number`,`bigint`]),ti(e,`expected`,[`number`,`bigint`]),this.assert(t<e,`expected ${t} to be less than ${e}`,`expected ${t} to be not less than ${e}`,e,t,!1)}),i(`toBeLessThanOrEqual`,function(e){let t=this._obj;return ti(t,`actual`,[`number`,`bigint`]),ti(e,`expected`,[`number`,`bigint`]),this.assert(t<=e,`expected ${t} to be less than or equal to ${e}`,`expected ${t} to be not less than or equal to ${e}`,e,t,!1)}),i(`toBeNaN`,function(){let e=t.flag(this,`object`);this.assert(Number.isNaN(e),`expected #{this} to be NaN`,`expected #{this} not to be NaN`,NaN,e)}),i(`toBeUndefined`,function(){let e=t.flag(this,`object`);this.assert(e===void 0,`expected #{this} to be undefined`,`expected #{this} not to be undefined`,void 0,e)}),i(`toBeNull`,function(){let e=t.flag(this,`object`);this.assert(e===null,`expected #{this} to be null`,`expected #{this} not to be null`,null,e)}),i(`toBeNullable`,function(){let e=t.flag(this,`object`);this.assert(e==null,`expected #{this} to be nullish`,`expected #{this} not to be nullish`,null,e)}),i(`toBeDefined`,function(){let e=t.flag(this,`object`);this.assert(e!==void 0,`expected #{this} to be defined`,`expected #{this} to be undefined`,e)}),i(`toBeTypeOf`,function(e){let t=typeof this._obj,n=e===t;return this.assert(n,`expected #{this} to be type of #{exp}`,`expected #{this} not to be type of #{exp}`,e,t)}),i(`toBeInstanceOf`,function(e){return this.instanceOf(e)}),i(`toHaveLength`,function(e){return this.have.length(e)}),i(`toHaveProperty`,function(...e){Array.isArray(e[0])&&(e[0]=e[0].map(e=>String(e).replace(/([.[\]])/g,`\\$1`)).join(`.`));let n=this._obj;if(n==null)throw TypeError(`.toHaveProperty() expects to receive a valid object, but got ${n}`);let[i,a]=e,{value:o,exists:s}=Object.hasOwn(n,i)?{value:n[i],exists:!0}:t.getPathInfo(n,i),c=s&&(e.length===1||O(a,o,[...r,vh])),l=e.length===1?``:` with value ${Er(a,{truncate:40})}`;return this.assert(c,`expected #{this} to have property "${i}"${l}`,`expected #{this} to not have property "${i}"${l}`,a,s?o:void 0)}),i(`toBeCloseTo`,function(e,t=2){let n=this._obj,r=!1,i=0,a=0;return e===1/0&&n===1/0||e===-1/0&&n===-1/0?r=!0:(i=10**-t/2,a=Math.abs(n-e),r=a<i),this.assert(r,`expected #{this} to be close to #{exp}, received difference is ${a}, but expected ${i}`,`expected #{this} to not be close to #{exp}, received difference is ${a}, but expected ${i}`,e,n,!1)});function a(e){return function(e){if(!ps(e._obj))throw TypeError(`${t.inspect(e._obj)} is not a spy or a call to a spy!`)}(e),e._obj}i([`toHaveBeenCalledTimes`,`toBeCalledTimes`],function(e){let t=a(this),n=t.getMockName(),r=t.mock.calls.length;return this.assert(r===e,`expected "${n}" to be called #{exp} times, but got ${r} times`,`expected "${n}" to not be called #{exp} times`,e,r,!1)}),i(`toHaveBeenCalledOnce`,function(){let e=a(this),t=e.getMockName(),n=e.mock.calls.length;return this.assert(n===1,`expected "${t}" to be called once, but got ${n} times`,`expected "${t}" to not be called once`,1,n,!1)}),i([`toHaveBeenCalled`,`toBeCalled`],function(){let e=a(this),r=e.getMockName(),i=e.mock.calls.length,o=i>0,s=t.flag(this,`negate`),c=t.getMessage(this,[o,`expected "${r}" to be called at least once`,`expected "${r}" to not be called at all, but actually been called ${i} times`,!0,o]);if(o&&s&&(c=bg(e,c)),o&&s||!o&&!s)throw new n(c)});function o(e,t){return e.length===t.length&&e.every((e,n)=>O(e,t[n],[...r,vh]))}i([`toHaveBeenCalledWith`,`toBeCalledWith`],function(...e){let r=a(this),i=r.getMockName(),s=r.mock.calls.some(t=>o(t,e)),c=t.flag(this,`negate`);if(s&&c||!s&&!c){let a=t.getMessage(this,[s,`expected "${i}" to be called with arguments: #{exp}`,`expected "${i}" to not be called with arguments: #{exp}`,e]);throw new n(bg(r,a,e))}}),i(`toHaveBeenCalledExactlyOnceWith`,function(...e){let r=a(this),i=r.getMockName(),s=r.mock.calls.length,c=r.mock.calls.some(t=>o(t,e))&&s===1,l=t.flag(this,`negate`);if(c&&l||!c&&!l){let a=t.getMessage(this,[c,`expected "${i}" to be called once with arguments: #{exp}`,`expected "${i}" to not be called once with arguments: #{exp}`,e]);throw new n(bg(r,a,e))}}),i(`toHaveBeenNthCalledWith`,function(e,...t){let n=a(this),r=n.getMockName(),i=n.mock.calls[e-1],s=n.mock.calls.length,c=e<=s;this.assert(i&&o(i,t),`expected ${li(e)} "${r}" call to have been called with #{exp}${c?``:`, but called only ${s} times`}`,`expected ${li(e)} "${r}" call to not have been called with #{exp}`,t,i,c)}),i(`toHaveBeenLastCalledWith`,function(...e){let t=a(this),n=t.getMockName(),r=t.mock.calls.at(-1);this.assert(r&&o(r,e),`expected last "${n}" call to have been called with #{exp}`,`expected last "${n}" call to not have been called with #{exp}`,e,r)});function s(e,t,n){let r=e.mock.invocationCallOrder,i=t.mock.invocationCallOrder;return r.length===0?!n:i.length!==0&&r[0]<i[0]}i([`toHaveBeenCalledBefore`],function(e,n=!0){let r=a(this);if(!ps(e))throw TypeError(`${t.inspect(e)} is not a spy or a call to a spy`);this.assert(s(r,e,n),`expected "${r.getMockName()}" to have been called before "${e.getMockName()}"`,`expected "${r.getMockName()}" to not have been called before "${e.getMockName()}"`,e,r)}),i([`toHaveBeenCalledAfter`],function(e,n=!0){let r=a(this);if(!ps(e))throw TypeError(`${t.inspect(e)} is not a spy or a call to a spy`);this.assert(s(e,r,n),`expected "${r.getMockName()}" to have been called after "${e.getMockName()}"`,`expected "${r.getMockName()}" to not have been called after "${e.getMockName()}"`,e,r)}),i([`toThrow`,`toThrowError`],function(e){if(typeof e==`string`||e===void 0||e instanceof RegExp)return this.throws(e);let i=this._obj,a=t.flag(this,`promise`),o=t.flag(this,`negate`),s=null;if(a===`rejects`)s=i;else if(a===`resolves`&&typeof i!=`function`){if(o)return;{let e=t.flag(this,`message`)||`expected promise to throw an error, but it didn't`;throw new n(e,{showDiff:!1},t.flag(this,`ssfi`))}}else{let e=!1;try{i()}catch(t){e=!0,s=t}if(!e&&!o){let e=t.flag(this,`message`)||`expected function to throw an error, but it didn't`;throw new n(e,{showDiff:!1},t.flag(this,`ssfi`))}}if(typeof e==`function`){let t=e.name||e.prototype.constructor.name;return this.assert(s&&s instanceof e,`expected error to be instance of ${t}`,`expected error not to be instance of ${t}`,e,s)}if(eh(e)){let t=O(s,e,[...r,vh]);return this.assert(t,`expected a thrown error to be #{exp}`,`expected a thrown error not to be #{exp}`,e,s)}if(typeof e==`object`&&`asymmetricMatch`in e&&typeof e.asymmetricMatch==`function`){let t=e;return this.assert(s&&t.asymmetricMatch(s,[...r,vh]),`expected error to match asymmetric matcher`,`expected error not to match asymmetric matcher`,t,s)}let c=O(s,e,[...r,vh]);return this.assert(c,`expected a thrown value to equal #{exp}`,`expected a thrown value not to equal #{exp}`,e,s)}),[{name:`toHaveResolved`,condition:e=>e.mock.settledResults.length>0&&e.mock.settledResults.some(({type:e})=>e===`fulfilled`),action:`resolved`},{name:[`toHaveReturned`,`toReturn`],condition:e=>e.mock.calls.length>0&&e.mock.results.some(({type:e})=>e!==`throw`),action:`called`}].forEach(({name:e,condition:t,action:n})=>{i(e,function(){let e=a(this),r=e.getMockName(),i=t(e);this.assert(i,`expected "${r}" to be successfully ${n} at least once`,`expected "${r}" to not be successfully ${n}`,i,!i,!1)})}),[{name:`toHaveResolvedTimes`,condition:(e,t)=>e.mock.settledResults.reduce((e,{type:t})=>t===`fulfilled`?++e:e,0)===t,action:`resolved`},{name:[`toHaveReturnedTimes`,`toReturnTimes`],condition:(e,t)=>e.mock.results.reduce((e,{type:t})=>t===`throw`?e:++e,0)===t,action:`called`}].forEach(({name:e,condition:t,action:n})=>{i(e,function(e){let r=a(this),i=r.getMockName(),o=t(r,e);this.assert(o,`expected "${i}" to be successfully ${n} ${e} times`,`expected "${i}" to not be successfully ${n} ${e} times`,`expected resolved times: ${e}`,`received resolved times: ${o}`,!1)})}),[{name:`toHaveResolvedWith`,condition:(e,t)=>e.mock.settledResults.some(({type:e,value:n})=>e===`fulfilled`&&O(t,n,[...r,vh])),action:`resolve`},{name:[`toHaveReturnedWith`,`toReturnWith`],condition:(e,t)=>e.mock.results.some(({type:e,value:n})=>e===`return`&&O(t,n,[...r,vh])),action:`return`}].forEach(({name:e,condition:r,action:o})=>{i(e,function(e){let i=a(this),s=r(i,e),c=t.flag(this,`negate`);if(s&&c||!s&&!c){let r=i.getMockName(),a=t.getMessage(this,[s,`expected "${r}" to ${o} with: #{exp} at least once`,`expected "${r}" to not ${o} with: #{exp}`,e]),c=o===`return`?i.mock.results:i.mock.settledResults;throw new n(function(e,t,n,r){return t.length&&(n+=_.gray(`

Received:

${t.map((t,n)=>{let i=_.bold(`  ${li(n+1)} ${e.getMockName()} call return:

`);return i+=r?yg(r,t.value):wr(t).split(`
`).map(e=>`    ${e}`).join(`
`),i+=`
`}).join(`
`)}`)),n+=_.gray(`

Number of calls: ${_.bold(e.mock.calls.length)}
`)}(i,c,a,e))}})}),[{name:`toHaveLastResolvedWith`,condition:(e,t)=>{let n=e.mock.settledResults.at(-1);return!!(n&&n.type===`fulfilled`&&O(n.value,t,[...r,vh]))},action:`resolve`},{name:`toHaveLastReturnedWith`,condition:(e,t)=>{let n=e.mock.results.at(-1);return!!(n&&n.type===`return`&&O(n.value,t,[...r,vh]))},action:`return`}].forEach(({name:e,condition:t,action:n})=>{i(e,function(e){let r=a(this),i=(n===`return`?r.mock.results:r.mock.settledResults).at(-1),o=r.getMockName();this.assert(t(r,e),`expected last "${o}" call to ${n} #{exp}`,`expected last "${o}" call to not ${n} #{exp}`,e,i?.value)})}),[{name:`toHaveNthResolvedWith`,condition:(e,t,n)=>{let i=e.mock.settledResults[t-1];return i&&i.type===`fulfilled`&&O(i.value,n,[...r,vh])},action:`resolve`},{name:`toHaveNthReturnedWith`,condition:(e,t,n)=>{let i=e.mock.results[t-1];return i&&i.type===`return`&&O(i.value,n,[...r,vh])},action:`return`}].forEach(({name:e,condition:t,action:n})=>{i(e,function(e,r){let i=a(this),o=i.getMockName(),s=(n===`return`?i.mock.results:i.mock.settledResults)[e-1],c=`${li(e)} call`;this.assert(t(i,e,r),`expected ${c} "${o}" call to ${n} #{exp}`,`expected ${c} "${o}" call to not ${n} #{exp}`,r,s?.value)})}),i(`withContext`,function(e){for(let n in e)t.flag(this,n,e[n]);return this}),t.addProperty(e.Assertion.prototype,`resolves`,function(){let r=Error(`resolves`);t.flag(this,`promise`,`resolves`),t.flag(this,`error`,r);let i=t.flag(this,`vitest-test`),a=t.flag(this,`object`);if(t.flag(this,`poll`))throw SyntaxError(`expect.poll() is not supported in combination with .resolves`);if(typeof a?.then!=`function`)throw TypeError(`You must provide a Promise to expect() when using .resolves, not '${typeof a}'.`);let o=new Proxy(this,{get:(s,c,l)=>{let u=Reflect.get(s,c,l);return typeof u==`function`?(...e)=>{t.flag(this,`_name`,c);let o=Promise.resolve(a).then(n=>(t.flag(this,`object`,n),u.call(this,...e)),e=>{let r=new n(`promise rejected "${t.inspect(e)}" instead of resolving`,{showDiff:!1});throw r.cause=e,r}).catch(e=>{throw eh(e)&&r.stack&&(e.stack=r.stack.replace(r.message,e.message)),e});return hg(i,o,mg(t,this,!!e.length),r,t.flag(this,`soft`))}:u instanceof e.Assertion?o:u}});return o}),t.addProperty(e.Assertion.prototype,`rejects`,function(){let r=Error(`rejects`);t.flag(this,`promise`,`rejects`),t.flag(this,`error`,r);let i=t.flag(this,`vitest-test`),a=t.flag(this,`object`),o=typeof a==`function`?a():a;if(t.flag(this,`poll`))throw SyntaxError(`expect.poll() is not supported in combination with .rejects`);if(typeof o?.then!=`function`)throw TypeError(`You must provide a Promise to expect() when using .rejects, not '${typeof o}'.`);let s=new Proxy(this,{get:(a,c,l)=>{let u=Reflect.get(a,c,l);return typeof u==`function`?(...e)=>{t.flag(this,`_name`,c);let a=Promise.resolve(o).then(e=>{throw new n(`promise resolved "${t.inspect(e)}" instead of rejecting`,{showDiff:!0,expected:Error(`rejected promise`),actual:e})},n=>(t.flag(this,`object`,n),u.call(this,...e))).catch(e=>{throw eh(e)&&r.stack&&(e.stack=r.stack.replace(r.message,e.message)),e});return hg(i,a,mg(t,this,!!e.length),r,t.flag(this,`soft`))}:u instanceof e.Assertion?s:u}});return s})};function yg(e,t){let{replacedExpected:n,replacedActual:r}=Eo(oi(t,{forceWritable:!0}),oi(e,{forceWritable:!0}));return ho(n,r,{omitAnnotationLines:!0})}function bg(e,t,n){return e.mock.calls.length&&(t+=_.gray(`

Received:

${e.mock.calls.map((t,r)=>{let i=_.bold(`  ${li(r+1)} ${e.getMockName()} call:

`);return i+=n?yg(n,t):wr(t).split(`
`).map(e=>`    ${e}`).join(`
`),i+=`
`}).join(`
`)}`)),t+=_.gray(`

Number of calls: ${_.bold(e.mock.calls.length)}
`)}var xg=Object.defineProperty,Sg=(e,t,n)=>t in e?xg(e,t,{enumerable:!0,configurable:!0,writable:!0,value:n}):e[t]=n,k=(e,t,n)=>Sg(e,typeof t==`symbol`?t:t+``,n),Cg,wg,Tg,Eg,e_;function t_(e){return e.method!==void 0}var n_;{let e=n_||={};e.create=function(e){return e}}var r_;(function(e){e.parseError=-32700,e.invalidRequest=-32600,e.methodNotFound=-32601,e.invalidParams=-32602,e.internalError=-32603;function t(e){return-32099<=e&&e<=-32e3}e.isServerError=t,e.serverError=function(e){if(!t(e))throw Error(`Invalid range for a server error.`);return e},e.unexpectedServerError=-32e3,e.isApplicationError=function(e){return!0},e.applicationError=function(e){return e},e.genericApplicationError=-320100})(r_||={});var i_=class{constructor(){k(this,`listeners`,new Set),k(this,`event`,e=>(this.listeners.add(e),{dispose:()=>{this.listeners.delete(e)}}))}fire(e){this.listeners.forEach(t=>t(e))}},a_=class{constructor(e){k(this,`_value`),k(this,`eventEmitter`),this._value=e,this.eventEmitter=new i_}get value(){return this._value}set value(e){this._value!==e&&(this._value=e,this.eventEmitter.fire(e))}get onChange(){return this.eventEmitter.event}};function o_(e,t){let n=setTimeout(t,e);return{dispose:()=>clearTimeout(n)}}function s_(e,t,n){return e instanceof Set?(e.add(t),{dispose:()=>e.delete(t)}):(e.set(t,n),{dispose:()=>e.delete(t)})}var c_=class{constructor(){k(this,`_state`,`none`),k(this,`promise`),k(this,`resolve`,()=>{}),k(this,`reject`,()=>{}),this.promise=new Promise((e,t)=>{this.resolve=e,this.reject=t})}get state(){return this._state}};Cg=class{constructor(){k(this,`_unprocessedMessages`,[]),k(this,`_messageListener`),k(this,`id`,Cg.id++),k(this,`_state`,new a_({state:`open`})),k(this,`state`,this._state)}setListener(e){if(this._messageListener=e,e)for(;this._unprocessedMessages.length>0&&this._messageListener!==void 0;){let e=this._unprocessedMessages.shift();this._messageListener(e)}}send(e){return this._sendImpl(e)}_dispatchReceivedMessage(e){this._unprocessedMessages.length===0&&this._messageListener?this._messageListener(e):this._unprocessedMessages.push(e)}_onConnectionClosed(){this._state.value={state:`closed`,error:void 0}}log(e){return new l_(this,e??new u_)}},k(Cg,`id`,0);var l_=class{constructor(e,t){k(this,`baseStream`),k(this,`logger`),this.baseStream=e,this.logger=t}get state(){return this.baseStream.state}setListener(e){e===void 0?this.baseStream.setListener(void 0):this.baseStream.setListener(t=>{this.logger.log(this.baseStream,`incoming`,t),e(t)})}send(e){return this.logger.log(this.baseStream,`outgoing`,e),this.baseStream.send(e)}toString(){return`StreamLogger/${this.baseStream.toString()}`}},u_=class{log(e,t,n){console.log(`${t===`incoming`?`<-`:`->`} [${e.toString()}] ${JSON.stringify(n)}`)}},d_=class e{constructor(e){k(this,`connect`),this.connect=e}mapContext(t){return new e(e=>this.connect(e?f_(e,t):void 0))}};function f_(e,t){return{handleNotification:(n,r)=>e.handleNotification(n,t(r)),handleRequest:(n,r,i)=>e.handleRequest(n,r,t(i))}}var p_=class e{constructor(e,t,n){k(this,`_stream`),k(this,`_listener`),k(this,`_logger`),k(this,`_unprocessedResponses`,new Map),k(this,`_lastUsedRequestId`,0),this._stream=e,this._listener=t,this._logger=n,this._stream.setListener(e=>{t_(e)?e.id===void 0?this._processNotification(e):this._processRequest(e):this._processResponse(e)})}static createChannel(t,n){let r=!1;return new d_(i=>{if(r)throw Error(`A channel to the stream ${t} was already constructed!`);return r=!0,new e(t,i,n)})}get state(){return this._stream.state}async _processNotification(e){if(e.id!==void 0)throw Error();if(!this._listener)this._logger&&this._logger.debug({text:`Notification ignored`,message:e});else try{await this._listener.handleNotification({method:e.method,params:e.params||null})}catch(t){this._logger&&this._logger.warn({text:`Exception was thrown while handling notification: ${t}`,exception:t,message:e})}}async _processRequest(e){if(e.id===void 0)throw Error();let t,n;if(this._listener)try{t=await this._listener.handleRequest({method:e.method,params:e.params||null},e.id)}catch(n){this._logger&&this._logger.warn({text:`Exception was thrown while handling request: ${n}`,message:e,exception:n}),t={error:{code:r_.internalError,message:`An unexpected exception was thrown.`,data:void 0}}}else this._logger&&this._logger.debug({text:`Received request even though not listening for requests`,message:e}),t={error:{code:r_.methodNotFound,message:`This endpoint does not listen for requests or notifications.`,data:void 0}};n=`result`in t?{jsonrpc:`2.0`,id:e.id,result:t.result}:{jsonrpc:`2.0`,id:e.id,error:t.error},await this._stream.send(n)}_processResponse(e){let t=``+e.id,n=this._unprocessedResponses.get(t);n?(this._unprocessedResponses.delete(t),n(e)):this._logger&&this._logger.debug({text:`Got an unexpected response message`,message:e})}_newRequestId(){return this._lastUsedRequestId++}sendRequest(e,t,n){let r={jsonrpc:`2.0`,id:this._newRequestId(),method:e.method,params:e.params||void 0};return n&&n(r.id),new Promise((e,t)=>{let n=``+r.id;this._unprocessedResponses.set(n,n=>{`result`in n?e({result:n.result}):(n.error||t(Error(`Response had neither 'result' nor 'error' field set.`)),e({error:n.error}))}),this._stream.send(r).then(void 0,e=>{this._unprocessedResponses.delete(n),t(e)})})}sendNotification(e,t){let n={jsonrpc:`2.0`,id:void 0,method:e.method,params:e.params||void 0};return this._stream.send(n)}toString(){return`StreamChannel/`+this._stream.toString()}},m_;{let e=m_||={};e.sAny=function(){return{deserializeFromJson:e=>({hasErrors:!1,value:e}),serializeToJson:e=>e}},e.sEmptyObject=function(){return{deserializeFromJson:e=>({hasErrors:!1,value:{}}),serializeToJson:e=>({})}},e.sVoidFromNull=function(){return{deserializeFromJson:e=>({hasErrors:!1,value:void 0}),serializeToJson:e=>null}}}var h_=Symbol(`OptionalMethodNotFound`),g_=class{contextualize(e){return new __(this,e)}},__=class extends g_{constructor(e,t){super(),k(this,`underylingTypedChannel`),k(this,`converters`),this.underylingTypedChannel=e,this.converters=t}async request(e,t,n){let r=await this.converters.getSendContext(n);return this.underylingTypedChannel.request(e,t,r)}async notify(e,t,n){let r=await this.converters.getSendContext(n);return this.underylingTypedChannel.notify(e,t,r)}registerNotificationHandler(e,t){return this.underylingTypedChannel.registerNotificationHandler(e,async(e,n)=>await t(e,await this.converters.getNewContext(n)))}registerRequestHandler(e,t){return this.underylingTypedChannel.registerRequestHandler(e,async(e,n,r)=>await t(e,n,await this.converters.getNewContext(r)))}},v_=class e extends g_{constructor(e,t={}){super(),k(this,`channelCtor`),k(this,`_requestSender`),k(this,`_handler`,new Map),k(this,`_unknownNotificationHandler`,new Set),k(this,`_timeout`),k(this,`sendExceptionDetails`,!1),k(this,`_logger`),k(this,`listeningDeferred`,new c_),k(this,`onListening`,this.listeningDeferred.promise),k(this,`_requestDidErrorEventEmitter`,new i_),k(this,`onRequestDidError`,this._requestDidErrorEventEmitter.event),this.channelCtor=e,this._logger=t.logger,this.sendExceptionDetails=!!t.sendExceptionDetails,this._timeout=o_(1e3,()=>{this._requestSender||console.warn(`"${this.startListen.name}" has not been called within 1 second after construction of this channel. Did you forget to call it?`,this)})}static fromTransport(t,n={}){return new e(p_.createChannel(t,n.logger),n)}startListen(){if(this._requestSender)throw Error(`"${this.startListen.name}" can be called only once, but it already has been called.`);this._timeout&&=(this._timeout.dispose(),void 0),this._requestSender=this.channelCtor.connect({handleRequest:(e,t,n)=>this.handleRequest(e,t,n),handleNotification:(e,t)=>this.handleNotification(e,t)}),this.listeningDeferred.resolve()}checkChannel(e){if(!e)throw Error(`"${this.startListen.name}" must be called before any messages can be sent or received.`);return!0}async handleRequest(e,t,n){let r=this._handler.get(e.method);if(!r)return this._logger&&this._logger.debug({text:`No request handler for "${e.method}".`,data:{requestObject:e}}),{error:{code:r_.methodNotFound,message:`No request handler for "${e.method}".`,data:{method:e.method}}};if(r.kind!=`request`){let t=`"${e.method}" is registered as notification, but was sent as request.`;return this._logger&&this._logger.debug({text:t,data:{requestObject:e}}),{error:{code:r_.invalidRequest,message:t,data:{method:e.method}}}}let i=r.requestType.paramsSerializer.deserializeFromJson(e.params);if(i.hasErrors){let t=`Got invalid params: ${i.errorMessage}`;return this._logger&&this._logger.debug({text:t,data:{requestObject:e,errorMessage:i.errorMessage}}),{error:{code:r_.invalidParams,message:t,data:{errors:i.errorMessage}}}}{let a=i.value,o;try{let e=await r.handler(a,t,n);if(`error`in e||`errorMessage`in e){let t=e.error?r.requestType.errorSerializer.serializeToJson(e.error):void 0;o={error:{code:e.errorCode||r_.genericApplicationError,message:e.errorMessage||`An error was returned`,data:t}}}else o={result:r.requestType.resultSerializer.serializeToJson(e.ok)}}catch(t){t instanceof b_?o={error:{code:t.code,message:t.message}}:(this._logger&&this._logger.warn({text:`An exception was thrown while handling a request: ${t}.`,exception:t,data:{requestObject:e}}),o={error:{code:r_.unexpectedServerError,message:this.sendExceptionDetails?`An exception was thrown while handling a request: ${t}.`:`Server has thrown an unexpected exception`}})}return o}}async handleNotification(e,t){let n=this._handler.get(e.method);if(!n){for(let t of this._unknownNotificationHandler)t(e);this._unknownNotificationHandler.size===0&&this._logger&&this._logger.debug({text:`Unhandled notification "${e.method}"`,data:{requestObject:e}});return}if(n.kind!=`notification`){this._logger&&this._logger.debug({text:`"${e.method}" is registered as request, but was sent as notification.`,data:{requestObject:e}});return}let r=n.notificationType.paramsSerializer.deserializeFromJson(e.params);if(r.hasErrors){this._logger&&this._logger.debug({text:`Got invalid params: ${r}`,data:{requestObject:e,errorMessage:r.errorMessage}});return}let i=r.value;for(let r of n.handlers)try{r(i,t)}catch(t){this._logger&&this._logger.warn({text:`An exception was thrown while handling a notification: ${t}.`,exception:t,data:{requestObject:e}})}}registerUnknownNotificationHandler(e){return s_(this._unknownNotificationHandler,e)}registerRequestHandler(e,t){if(this._handler.get(e.method))throw Error(`Handler with method "${e.method}" already registered.`);return s_(this._handler,e.method,{kind:`request`,requestType:e,handler:t})}registerNotificationHandler(e,t){let n=this._handler.get(e.method);if(!n)n={kind:`notification`,notificationType:e,handlers:new Set},this._handler.set(e.method,n);else{if(n.kind!==`notification`)throw Error(`Method "${e.method}" was already registered as request handler.`);if(n.notificationType!==e)throw Error(`Method "${e.method}" was registered for a different type.`)}return s_(n.handlers,t)}getRegisteredTypes(){let e=[];for(let t of this._handler.values())t.kind===`notification`?e.push(t.notificationType):t.kind===`request`&&e.push(t.requestType);return e}async request(e,t,n){if(!this.checkChannel(this._requestSender))throw Error(`Impossible`);let r=e.paramsSerializer.serializeToJson(t);y_(r);let i=await this._requestSender.sendRequest({method:e.method,params:r},n);if(`error`in i){if(e.isOptional&&i.error.code===r_.methodNotFound)return h_;let t;if(i.error.data!==void 0){let n=e.errorSerializer.deserializeFromJson(i.error.data);if(n.hasErrors)throw Error(n.errorMessage);t=n.value}else t=void 0;let n=new b_(i.error.message,t,i.error.code);throw this._requestDidErrorEventEmitter.fire({error:n}),n}{let t=e.resultSerializer.deserializeFromJson(i.result);if(t.hasErrors)throw Error(`Could not deserialize response: `+t.errorMessage+`

${JSON.stringify(i,null,2)}`);return t.value}}async notify(e,t,n){if(!this.checkChannel(this._requestSender))throw Error();let r=e.paramsSerializer.serializeToJson(t);y_(r),this._requestSender.sendNotification({method:e.method,params:r},n)}};function y_(e){if(e!==null&&Array.isArray(e)&&typeof e!=`object`)throw Error(`Invalid value! Only null, array and object is allowed.`)}var b_=class e extends Error{constructor(t,n,r=r_.genericApplicationError){super(t),k(this,`data`),k(this,`code`),this.data=n,this.code=r,Object.setPrototypeOf(this,e.prototype)}},x_=class e{constructor(e,t,n,r,i=!1){k(this,`method`),k(this,`paramsSerializer`),k(this,`resultSerializer`),k(this,`errorSerializer`),k(this,`isOptional`),k(this,`kind`,`request`),this.method=e,this.paramsSerializer=t,this.resultSerializer=n,this.errorSerializer=r,this.isOptional=i}withMethod(t){return new e(t,this.paramsSerializer,this.resultSerializer,this.errorSerializer)}optional(){return new e(this.method,this.paramsSerializer,this.resultSerializer,this.errorSerializer,!0)}},S_=class e{constructor(e,t){k(this,`method`),k(this,`paramsSerializer`),k(this,`kind`,`notification`),this.method=e,this.paramsSerializer=t}withMethod(t){return new e(t,this.paramsSerializer)}};function A(e){return new x_((e||{}).method,m_.sAny(),m_.sAny(),m_.sAny())}function j(e){return new S_((e||{}).method,m_.sAny())}var C_=(wg=Symbol(),Tg=class{constructor(e){k(this,`error`),k(this,wg),this.error=e}},k(Tg,`factory`,e=>new Tg(e)),Tg);function w_(e){let t={};for(let[n,r]of Object.entries(e)){let e=r.method?r.method:n;t[n]=r.withMethod(e)}return t}var T_=class e{constructor(e=[],t,n){k(this,`tags`),k(this,`server`),k(this,`client`),this.tags=e,this.server=t,this.client=n}_onlyDesignTime(){return Error(`This property is not meant to be accessed at runtime`)}get TContractObject(){throw this._onlyDesignTime()}get TClientInterface(){throw this._onlyDesignTime()}get TServerInterface(){throw this._onlyDesignTime()}get TClientHandler(){throw this._onlyDesignTime()}get TServerHandler(){throw this._onlyDesignTime()}get TTags(){throw this._onlyDesignTime()}getInterface(e,t,n,r){let i=this.buildCounterpart(e,n),a=this.registerHandlers(e,t,r,i);return{counterpart:i,dispose:()=>a.dispose()}}buildCounterpart(e,t){let n={};for(let[r,i]of Object.entries(t)){let t;t=i.kind===`request`?i.isOptional?async(t,n)=>{t===void 0&&(t={});try{return await e.request(i,t,n)}catch(e){if(e&&e.code===r_.methodNotFound)return h_;throw e}}:(t,n)=>(t===void 0&&(t={}),e.request(i,t,n)):(t,n)=>(t===void 0&&(t={}),e.notify(i,t,n)),n[r]=t}return n}registerHandlers(e,t,n,r){let i=[];for(let[a,o]of Object.entries(t))if(o.kind===`request`){let t=n[a];if(!t)continue;let s=this.createRequestHandler(r,t);i.push(e.registerRequestHandler(o,s))}else{let t=n[a];t&&i.push(e.registerNotificationHandler(o,(e,n)=>{t(e,{context:n,counterpart:r})}))}return{dispose:()=>i.forEach(e=>e.dispose())}}createRequestHandler(e,t){return async(n,r,i)=>{let a=await t(n,{context:i,counterpart:e,newErr:C_.factory,requestId:r});return a instanceof C_?a.error:{ok:a}}}static getServerFromStream(e,t,n,r){let i=v_.fromTransport(t,n),{server:a}=e.getServer(i,r);return i.startListen(),{channel:i,server:a}}static registerServerToStream(e,t,n,r){let i=v_.fromTransport(t,n),{client:a}=e.registerServer(i,r);return i.startListen(),{channel:i,client:a}}getServer(e,t){let{counterpart:n,dispose:r}=this.getInterface(e,this.client,this.server,t);return{server:n,dispose:r}}registerServer(e,t){let{counterpart:n,dispose:r}=this.getInterface(e,this.server,this.client,t);return{client:n,dispose:r}}withContext(){return new e(this.tags,this.server,this.client)}},E_=(function(e){return e.Comment=`comment`,e.Imports=`imports`,e.Region=`region`,e})({}),e1=(function(e){return e[e.File=1]=`File`,e[e.Module=2]=`Module`,e[e.Namespace=3]=`Namespace`,e[e.Package=4]=`Package`,e[e.Class=5]=`Class`,e[e.Method=6]=`Method`,e[e.Property=7]=`Property`,e[e.Field=8]=`Field`,e[e.Constructor=9]=`Constructor`,e[e.Enum=10]=`Enum`,e[e.Interface=11]=`Interface`,e[e.Function=12]=`Function`,e[e.Variable=13]=`Variable`,e[e.Constant=14]=`Constant`,e[e.String=15]=`String`,e[e.Number=16]=`Number`,e[e.Boolean=17]=`Boolean`,e[e.Array=18]=`Array`,e[e.Object=19]=`Object`,e[e.Key=20]=`Key`,e[e.Null=21]=`Null`,e[e.EnumMember=22]=`EnumMember`,e[e.Struct=23]=`Struct`,e[e.Event=24]=`Event`,e[e.Operator=25]=`Operator`,e[e.TypeParameter=26]=`TypeParameter`,e})({}),t1=(function(e){return e[e.Deprecated=1]=`Deprecated`,e})({}),n1=(function(e){return e[e.Type=1]=`Type`,e[e.Parameter=2]=`Parameter`,e})({}),r1=(function(e){return e[e.Text=1]=`Text`,e[e.Method=2]=`Method`,e[e.Function=3]=`Function`,e[e.Constructor=4]=`Constructor`,e[e.Field=5]=`Field`,e[e.Variable=6]=`Variable`,e[e.Class=7]=`Class`,e[e.Interface=8]=`Interface`,e[e.Module=9]=`Module`,e[e.Property=10]=`Property`,e[e.Unit=11]=`Unit`,e[e.Value=12]=`Value`,e[e.Enum=13]=`Enum`,e[e.Keyword=14]=`Keyword`,e[e.Snippet=15]=`Snippet`,e[e.Color=16]=`Color`,e[e.File=17]=`File`,e[e.Reference=18]=`Reference`,e[e.Folder=19]=`Folder`,e[e.EnumMember=20]=`EnumMember`,e[e.Constant=21]=`Constant`,e[e.Struct=22]=`Struct`,e[e.Event=23]=`Event`,e[e.Operator=24]=`Operator`,e[e.TypeParameter=25]=`TypeParameter`,e})({}),i1=(function(e){return e[e.Deprecated=1]=`Deprecated`,e})({}),a1=(function(e){return e[e.PlainText=1]=`PlainText`,e[e.Snippet=2]=`Snippet`,e})({}),o1=(function(e){return e[e.Text=1]=`Text`,e[e.Read=2]=`Read`,e[e.Write=3]=`Write`,e})({}),s1=(function(e){return e.Empty=``,e.QuickFix=`quickfix`,e.Refactor=`refactor`,e.RefactorExtract=`refactor.extract`,e.RefactorInline=`refactor.inline`,e.RefactorRewrite=`refactor.rewrite`,e.Source=`source`,e.SourceOrganizeImports=`source.organizeImports`,e.SourceFixAll=`source.fixAll`,e})({}),c1=(function(e){return e[e.Error=1]=`Error`,e[e.Warning=2]=`Warning`,e[e.Information=3]=`Information`,e[e.Hint=4]=`Hint`,e})({}),l1=(function(e){return e[e.Unnecessary=1]=`Unnecessary`,e[e.Deprecated=2]=`Deprecated`,e})({}),u1=(function(e){return e[e.Invoked=1]=`Invoked`,e[e.TriggerCharacter=2]=`TriggerCharacter`,e[e.TriggerForIncompleteCompletions=3]=`TriggerForIncompleteCompletions`,e})({}),d1=(function(e){return e[e.Invoked=1]=`Invoked`,e[e.TriggerCharacter=2]=`TriggerCharacter`,e[e.ContentChange=3]=`ContentChange`,e})({}),f1=(function(e){return e[e.Invoked=1]=`Invoked`,e[e.Automatic=2]=`Automatic`,e})({}),M=class{constructor(e){this.method=e}},p1={textDocumentImplementation:new M(`textDocument/implementation`),textDocumentTypeDefinition:new M(`textDocument/typeDefinition`),textDocumentDocumentColor:new M(`textDocument/documentColor`),textDocumentColorPresentation:new M(`textDocument/colorPresentation`),textDocumentFoldingRange:new M(`textDocument/foldingRange`),textDocumentDeclaration:new M(`textDocument/declaration`),textDocumentSelectionRange:new M(`textDocument/selectionRange`),textDocumentPrepareCallHierarchy:new M(`textDocument/prepareCallHierarchy`),textDocumentSemanticTokensFull:new M(`textDocument/semanticTokens/full`),textDocumentSemanticTokensFullDelta:new M(`textDocument/semanticTokens/full/delta`),textDocumentLinkedEditingRange:new M(`textDocument/linkedEditingRange`),workspaceWillCreateFiles:new M(`workspace/willCreateFiles`),workspaceWillRenameFiles:new M(`workspace/willRenameFiles`),workspaceWillDeleteFiles:new M(`workspace/willDeleteFiles`),textDocumentMoniker:new M(`textDocument/moniker`),textDocumentPrepareTypeHierarchy:new M(`textDocument/prepareTypeHierarchy`),textDocumentInlineValue:new M(`textDocument/inlineValue`),textDocumentInlayHint:new M(`textDocument/inlayHint`),textDocumentDiagnostic:new M(`textDocument/diagnostic`),textDocumentInlineCompletion:new M(`textDocument/inlineCompletion`),textDocumentWillSaveWaitUntil:new M(`textDocument/willSaveWaitUntil`),textDocumentCompletion:new M(`textDocument/completion`),textDocumentHover:new M(`textDocument/hover`),textDocumentSignatureHelp:new M(`textDocument/signatureHelp`),textDocumentDefinition:new M(`textDocument/definition`),textDocumentReferences:new M(`textDocument/references`),textDocumentDocumentHighlight:new M(`textDocument/documentHighlight`),textDocumentDocumentSymbol:new M(`textDocument/documentSymbol`),textDocumentCodeAction:new M(`textDocument/codeAction`),workspaceSymbol:new M(`workspace/symbol`),textDocumentCodeLens:new M(`textDocument/codeLens`),textDocumentDocumentLink:new M(`textDocument/documentLink`),textDocumentFormatting:new M(`textDocument/formatting`),textDocumentRangeFormatting:new M(`textDocument/rangeFormatting`),textDocumentRangesFormatting:new M(`textDocument/rangesFormatting`),textDocumentOnTypeFormatting:new M(`textDocument/onTypeFormatting`),textDocumentRename:new M(`textDocument/rename`),workspaceExecuteCommand:new M(`workspace/executeCommand`),workspaceDidCreateFiles:new M(`workspace/didCreateFiles`),workspaceDidRenameFiles:new M(`workspace/didRenameFiles`),workspaceDidDeleteFiles:new M(`workspace/didDeleteFiles`),workspaceDidChangeConfiguration:new M(`workspace/didChangeConfiguration`),textDocumentDidOpen:new M(`textDocument/didOpen`),textDocumentDidChange:new M(`textDocument/didChange`),textDocumentDidClose:new M(`textDocument/didClose`),textDocumentDidSave:new M(`textDocument/didSave`),textDocumentWillSave:new M(`textDocument/willSave`),workspaceDidChangeWatchedFiles:new M(`workspace/didChangeWatchedFiles`)};(function(e){let t=w_(e.server),n=w_(e.client);return new T_(e.tags||[],t,n)})({server:{textDocumentImplementation:A({method:`textDocument/implementation`}),textDocumentTypeDefinition:A({method:`textDocument/typeDefinition`}),textDocumentDocumentColor:A({method:`textDocument/documentColor`}),textDocumentColorPresentation:A({method:`textDocument/colorPresentation`}),textDocumentFoldingRange:A({method:`textDocument/foldingRange`}),textDocumentDeclaration:A({method:`textDocument/declaration`}),textDocumentSelectionRange:A({method:`textDocument/selectionRange`}),textDocumentPrepareCallHierarchy:A({method:`textDocument/prepareCallHierarchy`}),callHierarchyIncomingCalls:A({method:`callHierarchy/incomingCalls`}),callHierarchyOutgoingCalls:A({method:`callHierarchy/outgoingCalls`}),textDocumentSemanticTokensFull:A({method:`textDocument/semanticTokens/full`}),textDocumentSemanticTokensFullDelta:A({method:`textDocument/semanticTokens/full/delta`}),textDocumentSemanticTokensRange:A({method:`textDocument/semanticTokens/range`}),textDocumentLinkedEditingRange:A({method:`textDocument/linkedEditingRange`}),workspaceWillCreateFiles:A({method:`workspace/willCreateFiles`}),workspaceWillRenameFiles:A({method:`workspace/willRenameFiles`}),workspaceWillDeleteFiles:A({method:`workspace/willDeleteFiles`}),textDocumentMoniker:A({method:`textDocument/moniker`}),textDocumentPrepareTypeHierarchy:A({method:`textDocument/prepareTypeHierarchy`}),typeHierarchySupertypes:A({method:`typeHierarchy/supertypes`}),typeHierarchySubtypes:A({method:`typeHierarchy/subtypes`}),textDocumentInlineValue:A({method:`textDocument/inlineValue`}),textDocumentInlayHint:A({method:`textDocument/inlayHint`}),inlayHintResolve:A({method:`inlayHint/resolve`}),textDocumentDiagnostic:A({method:`textDocument/diagnostic`}),workspaceDiagnostic:A({method:`workspace/diagnostic`}),textDocumentInlineCompletion:A({method:`textDocument/inlineCompletion`}),initialize:A({method:`initialize`}),shutdown:A({method:`shutdown`}),textDocumentWillSaveWaitUntil:A({method:`textDocument/willSaveWaitUntil`}),textDocumentCompletion:A({method:`textDocument/completion`}),completionItemResolve:A({method:`completionItem/resolve`}),textDocumentHover:A({method:`textDocument/hover`}),textDocumentSignatureHelp:A({method:`textDocument/signatureHelp`}),textDocumentDefinition:A({method:`textDocument/definition`}),textDocumentReferences:A({method:`textDocument/references`}),textDocumentDocumentHighlight:A({method:`textDocument/documentHighlight`}),textDocumentDocumentSymbol:A({method:`textDocument/documentSymbol`}),textDocumentCodeAction:A({method:`textDocument/codeAction`}),codeActionResolve:A({method:`codeAction/resolve`}),workspaceSymbol:A({method:`workspace/symbol`}),workspaceSymbolResolve:A({method:`workspaceSymbol/resolve`}),textDocumentCodeLens:A({method:`textDocument/codeLens`}),codeLensResolve:A({method:`codeLens/resolve`}),textDocumentDocumentLink:A({method:`textDocument/documentLink`}),documentLinkResolve:A({method:`documentLink/resolve`}),textDocumentFormatting:A({method:`textDocument/formatting`}),textDocumentRangeFormatting:A({method:`textDocument/rangeFormatting`}),textDocumentRangesFormatting:A({method:`textDocument/rangesFormatting`}),textDocumentOnTypeFormatting:A({method:`textDocument/onTypeFormatting`}),textDocumentRename:A({method:`textDocument/rename`}),textDocumentPrepareRename:A({method:`textDocument/prepareRename`}),workspaceExecuteCommand:A({method:`workspace/executeCommand`}),workspaceDidChangeWorkspaceFolders:j({method:`workspace/didChangeWorkspaceFolders`}),windowWorkDoneProgressCancel:j({method:`window/workDoneProgress/cancel`}),workspaceDidCreateFiles:j({method:`workspace/didCreateFiles`}),workspaceDidRenameFiles:j({method:`workspace/didRenameFiles`}),workspaceDidDeleteFiles:j({method:`workspace/didDeleteFiles`}),notebookDocumentDidOpen:j({method:`notebookDocument/didOpen`}),notebookDocumentDidChange:j({method:`notebookDocument/didChange`}),notebookDocumentDidSave:j({method:`notebookDocument/didSave`}),notebookDocumentDidClose:j({method:`notebookDocument/didClose`}),initialized:j({method:`initialized`}),exit:j({method:`exit`}),workspaceDidChangeConfiguration:j({method:`workspace/didChangeConfiguration`}),textDocumentDidOpen:j({method:`textDocument/didOpen`}),textDocumentDidChange:j({method:`textDocument/didChange`}),textDocumentDidClose:j({method:`textDocument/didClose`}),textDocumentDidSave:j({method:`textDocument/didSave`}),textDocumentWillSave:j({method:`textDocument/willSave`}),workspaceDidChangeWatchedFiles:j({method:`workspace/didChangeWatchedFiles`}),setTrace:j({method:`$/setTrace`}),cancelRequest:j({method:`$/cancelRequest`}),progress:j({method:`$/progress`})},client:{workspaceWorkspaceFolders:A({method:`workspace/workspaceFolders`}).optional(),workspaceConfiguration:A({method:`workspace/configuration`}).optional(),workspaceFoldingRangeRefresh:A({method:`workspace/foldingRange/refresh`}).optional(),windowWorkDoneProgressCreate:A({method:`window/workDoneProgress/create`}).optional(),workspaceSemanticTokensRefresh:A({method:`workspace/semanticTokens/refresh`}).optional(),windowShowDocument:A({method:`window/showDocument`}).optional(),workspaceInlineValueRefresh:A({method:`workspace/inlineValue/refresh`}).optional(),workspaceInlayHintRefresh:A({method:`workspace/inlayHint/refresh`}).optional(),workspaceDiagnosticRefresh:A({method:`workspace/diagnostic/refresh`}).optional(),clientRegisterCapability:A({method:`client/registerCapability`}).optional(),clientUnregisterCapability:A({method:`client/unregisterCapability`}).optional(),windowShowMessageRequest:A({method:`window/showMessageRequest`}).optional(),workspaceCodeLensRefresh:A({method:`workspace/codeLens/refresh`}).optional(),workspaceApplyEdit:A({method:`workspace/applyEdit`}).optional(),windowShowMessage:j({method:`window/showMessage`}),windowLogMessage:j({method:`window/logMessage`}),telemetryEvent:j({method:`telemetry/event`}),textDocumentPublishDiagnostics:j({method:`textDocument/publishDiagnostics`}),logTrace:j({method:`$/logTrace`}),cancelRequest:j({method:`$/cancelRequest`}),progress:j({method:`$/progress`})}}),Eg=class{constructor(){k(this,`_store`,new m1)}dispose(){this._store.dispose()}_register(e){if(e===this)throw Error(`Cannot register a disposable on itself!`);return this._store.add(e)}},k(Eg,`None`,Object.freeze({dispose(){}}));var m1=(e_=class{constructor(){k(this,`_toDispose`,new Set),k(this,`_isDisposed`,!1)}dispose(){this._isDisposed||(this._isDisposed=!0,this.clear())}clear(){if(this._toDispose.size!==0)try{for(let e of this._toDispose)e.dispose()}finally{this._toDispose.clear()}}add(e){if(!e)return e;if(e===this)throw Error(`Cannot register a disposable on itself!`);return this._isDisposed?e_.DISABLE_DISPOSED_WARNING||console.warn(Error(`Trying to add a disposable to a DisposableStore that has already been disposed of. The added object will be leaked!`).stack):this._toDispose.add(e),e}},k(e_,`DISABLE_DISPOSED_WARNING`,!1),e_);s1.Empty,s1.QuickFix,s1.Refactor,s1.RefactorExtract,s1.RefactorInline,s1.RefactorRewrite,s1.Source,s1.SourceOrganizeImports,s1.SourceFixAll,o.CodeActionTriggerType.Invoke,f1.Invoked,o.CodeActionTriggerType.Auto,f1.Automatic,r1.Text,o.CompletionItemKind.Text,r1.Method,o.CompletionItemKind.Method,r1.Function,o.CompletionItemKind.Function,r1.Constructor,o.CompletionItemKind.Constructor,r1.Field,o.CompletionItemKind.Field,r1.Variable,o.CompletionItemKind.Variable,r1.Class,o.CompletionItemKind.Class,r1.Interface,o.CompletionItemKind.Interface,r1.Module,o.CompletionItemKind.Module,r1.Property,o.CompletionItemKind.Property,r1.Unit,o.CompletionItemKind.Unit,r1.Value,o.CompletionItemKind.Value,r1.Enum,o.CompletionItemKind.Enum,r1.Keyword,o.CompletionItemKind.Keyword,r1.Snippet,o.CompletionItemKind.Snippet,r1.Color,o.CompletionItemKind.Color,r1.File,o.CompletionItemKind.File,r1.Reference,o.CompletionItemKind.Reference,r1.Folder,o.CompletionItemKind.Folder,r1.EnumMember,o.CompletionItemKind.EnumMember,r1.Constant,o.CompletionItemKind.Constant,r1.Struct,o.CompletionItemKind.Struct,r1.Event,o.CompletionItemKind.Event,r1.Operator,o.CompletionItemKind.Operator,r1.TypeParameter,o.CompletionItemKind.TypeParameter,i1.Deprecated,o.CompletionItemTag.Deprecated,o.CompletionTriggerKind.Invoke,u1.Invoked,o.CompletionTriggerKind.TriggerCharacter,u1.TriggerCharacter,o.CompletionTriggerKind.TriggerForIncompleteCompletions,u1.TriggerForIncompleteCompletions,a1.Snippet,o.CompletionItemInsertTextRule.InsertAsSnippet,e1.File,o.SymbolKind.File,e1.Module,o.SymbolKind.Module,e1.Namespace,o.SymbolKind.Namespace,e1.Package,o.SymbolKind.Package,e1.Class,o.SymbolKind.Class,e1.Method,o.SymbolKind.Method,e1.Property,o.SymbolKind.Property,e1.Field,o.SymbolKind.Field,e1.Constructor,o.SymbolKind.Constructor,e1.Enum,o.SymbolKind.Enum,e1.Interface,o.SymbolKind.Interface,e1.Function,o.SymbolKind.Function,e1.Variable,o.SymbolKind.Variable,e1.Constant,o.SymbolKind.Constant,e1.String,o.SymbolKind.String,e1.Number,o.SymbolKind.Number,e1.Boolean,o.SymbolKind.Boolean,e1.Array,o.SymbolKind.Array,e1.Object,o.SymbolKind.Object,e1.Key,o.SymbolKind.Key,e1.Null,o.SymbolKind.Null,e1.EnumMember,o.SymbolKind.EnumMember,e1.Struct,o.SymbolKind.Struct,e1.Event,o.SymbolKind.Event,e1.Operator,o.SymbolKind.Operator,e1.TypeParameter,o.SymbolKind.TypeParameter,t1.Deprecated,o.SymbolTag.Deprecated,o1.Text,o.DocumentHighlightKind.Text,o1.Read,o.DocumentHighlightKind.Read,o1.Write,o.DocumentHighlightKind.Write,E_.Comment,o.FoldingRangeKind.Comment,E_.Imports,o.FoldingRangeKind.Imports,E_.Region,o.FoldingRangeKind.Region,r.Error,c1.Error,r.Warning,c1.Warning,r.Info,c1.Information,r.Hint,c1.Hint,c1.Error,r.Error,c1.Warning,r.Warning,c1.Information,r.Info,c1.Hint,r.Hint,l1.Unnecessary,a.Unnecessary,l1.Deprecated,a.Deprecated,o.SignatureHelpTriggerKind.Invoke,d1.Invoked,o.SignatureHelpTriggerKind.TriggerCharacter,d1.TriggerCharacter,o.SignatureHelpTriggerKind.ContentChange,d1.ContentChange,n1.Type,o.InlayHintKind.Type,n1.Parameter,o.InlayHintKind.Parameter,new Map([...Object.values(p1)].map(e=>[e.method,e])),typeof WebSocket<`u`||(typeof MozWebSocket<`u`?MozWebSocket:typeof global<`u`?global.WebSocket||global.MozWebSocket:typeof window<`u`?window.WebSocket||window.MozWebSocket:typeof self<`u`&&(self.WebSocket||self.MozWebSocket));var h1={},g1={},_1=class e{static getOrCreate(t){return g1[t]||(g1[t]=new e(t)),g1[t]}constructor(e){this._languageId=e,this._loadingTriggered=!1,this._lazyLoadPromise=new Promise((e,t)=>{this._lazyLoadPromiseResolve=e,this._lazyLoadPromiseReject=t})}load(){return this._loadingTriggered||(this._loadingTriggered=!0,h1[this._languageId].loader().then(e=>this._lazyLoadPromiseResolve(e),e=>this._lazyLoadPromiseReject(e))),this._lazyLoadPromise}};function N(e){let t=e.id;h1[t]=e,o.register(e);let n=_1.getOrCreate(t);o.registerTokensProviderFactory(t,{create:async()=>(await n.load()).language}),o.onLanguageEncountered(t,async()=>{let e=await n.load();o.setLanguageConfiguration(t,e.conf)})}N({id:`abap`,extensions:[`.abap`],aliases:[`abap`,`ABAP`],loader:()=>l(()=>import(`./abap-08VXUWAP.js`),[])}),N({id:`apex`,extensions:[`.cls`],aliases:[`Apex`,`apex`],mimetypes:[`text/x-apex-source`,`text/x-apex`],loader:()=>l(()=>import(`./apex-BWPQTe0t.js`),[])}),N({id:`azcli`,extensions:[`.azcli`],aliases:[`Azure CLI`,`azcli`],loader:()=>l(()=>import(`./azcli-Bc_sGQ0U.js`),[])}),N({id:`bat`,extensions:[`.bat`,`.cmd`],aliases:[`Batch`,`bat`],loader:()=>l(()=>import(`./bat-i0X4ZdIN.js`),[])}),N({id:`bicep`,extensions:[`.bicep`],aliases:[`Bicep`],loader:()=>l(()=>import(`./bicep-dWFmsjvo.js`),[])}),N({id:`cameligo`,extensions:[`.mligo`],aliases:[`Cameligo`],loader:()=>l(()=>import(`./cameligo-DMUM7wLl.js`),[])}),N({id:`clojure`,extensions:[`.clj`,`.cljs`,`.cljc`,`.edn`],aliases:[`clojure`,`Clojure`],loader:()=>l(()=>import(`./clojure-Cm7r79vr.js`),[])}),N({id:`coffeescript`,extensions:[`.coffee`],aliases:[`CoffeeScript`,`coffeescript`,`coffee`],mimetypes:[`text/x-coffeescript`,`text/coffeescript`],loader:()=>l(()=>import(`./coffee-Ba7i2nA0.js`),[])}),N({id:`c`,extensions:[`.c`,`.h`],aliases:[`C`,`c`],loader:()=>l(()=>import(`./cpp-C7h46wYY.js`),[])}),N({id:`cpp`,extensions:[`.cpp`,`.cc`,`.cxx`,`.hpp`,`.hh`,`.hxx`],aliases:[`C++`,`Cpp`,`cpp`],loader:()=>l(()=>import(`./cpp-C7h46wYY.js`),[])}),N({id:`csharp`,extensions:[`.cs`,`.csx`,`.cake`],aliases:[`C#`,`csharp`],loader:()=>l(()=>import(`./csharp-BKxtCVv1.js`),[])}),N({id:`csp`,extensions:[`.csp`],aliases:[`CSP`,`csp`],loader:()=>l(()=>import(`./csp-bTuwJoIa.js`),[])}),N({id:`css`,extensions:[`.css`],aliases:[`CSS`,`css`],mimetypes:[`text/css`],loader:()=>l(()=>import(`./css-DIMkf-bt.js`),[])}),N({id:`cypher`,extensions:[`.cypher`,`.cyp`],aliases:[`Cypher`,`OpenCypher`],loader:()=>l(()=>import(`./cypher-CVaqCwHa.js`),[])}),N({id:`dart`,extensions:[`.dart`],aliases:[`Dart`,`dart`],mimetypes:[`text/x-dart-source`,`text/x-dart`],loader:()=>l(()=>import(`./dart-onAF5SnQ.js`),[])}),N({id:`dockerfile`,extensions:[`.dockerfile`],filenames:[`Dockerfile`],aliases:[`Dockerfile`],loader:()=>l(()=>import(`./dockerfile-DZFCIeNp.js`),[])}),N({id:`ecl`,extensions:[`.ecl`],aliases:[`ECL`,`Ecl`,`ecl`],loader:()=>l(()=>import(`./ecl-94qehhXe.js`),[])}),N({id:`elixir`,extensions:[`.ex`,`.exs`],aliases:[`Elixir`,`elixir`,`ex`],loader:()=>l(()=>import(`./elixir-DLKbichz.js`),[])}),N({id:`flow9`,extensions:[`.flow`],aliases:[`Flow9`,`Flow`,`flow9`,`flow`],loader:()=>l(()=>import(`./flow9-C5_-GSwl.js`),[])}),N({id:`fsharp`,extensions:[`.fs`,`.fsi`,`.ml`,`.mli`,`.fsx`,`.fsscript`],aliases:[`F#`,`FSharp`,`fsharp`],loader:()=>l(()=>import(`./fsharp-C8Ef5oNN.js`),[])}),N({id:`freemarker2`,extensions:[`.ftl`,`.ftlh`,`.ftlx`],aliases:[`FreeMarker2`,`Apache FreeMarker2`],loader:()=>l(()=>import(`./freemarker2-Bf3f6YnD.js`).then(e=>e.TagAutoInterpolationDollar),__vite__mapDeps([0,1,2]))}),N({id:`freemarker2.tag-angle.interpolation-dollar`,aliases:[`FreeMarker2 (Angle/Dollar)`,`Apache FreeMarker2 (Angle/Dollar)`],loader:()=>l(()=>import(`./freemarker2-Bf3f6YnD.js`).then(e=>e.TagAngleInterpolationDollar),__vite__mapDeps([0,1,2]))}),N({id:`freemarker2.tag-bracket.interpolation-dollar`,aliases:[`FreeMarker2 (Bracket/Dollar)`,`Apache FreeMarker2 (Bracket/Dollar)`],loader:()=>l(()=>import(`./freemarker2-Bf3f6YnD.js`).then(e=>e.TagBracketInterpolationDollar),__vite__mapDeps([0,1,2]))}),N({id:`freemarker2.tag-angle.interpolation-bracket`,aliases:[`FreeMarker2 (Angle/Bracket)`,`Apache FreeMarker2 (Angle/Bracket)`],loader:()=>l(()=>import(`./freemarker2-Bf3f6YnD.js`).then(e=>e.TagAngleInterpolationBracket),__vite__mapDeps([0,1,2]))}),N({id:`freemarker2.tag-bracket.interpolation-bracket`,aliases:[`FreeMarker2 (Bracket/Bracket)`,`Apache FreeMarker2 (Bracket/Bracket)`],loader:()=>l(()=>import(`./freemarker2-Bf3f6YnD.js`).then(e=>e.TagBracketInterpolationBracket),__vite__mapDeps([0,1,2]))}),N({id:`freemarker2.tag-auto.interpolation-dollar`,aliases:[`FreeMarker2 (Auto/Dollar)`,`Apache FreeMarker2 (Auto/Dollar)`],loader:()=>l(()=>import(`./freemarker2-Bf3f6YnD.js`).then(e=>e.TagAutoInterpolationDollar),__vite__mapDeps([0,1,2]))}),N({id:`freemarker2.tag-auto.interpolation-bracket`,aliases:[`FreeMarker2 (Auto/Bracket)`,`Apache FreeMarker2 (Auto/Bracket)`],loader:()=>l(()=>import(`./freemarker2-Bf3f6YnD.js`).then(e=>e.TagAutoInterpolationBracket),__vite__mapDeps([0,1,2]))}),N({id:`go`,extensions:[`.go`],aliases:[`Go`],loader:()=>l(()=>import(`./go-C-y9NEjX.js`),[])}),N({id:`graphql`,extensions:[`.graphql`,`.gql`],aliases:[`GraphQL`,`graphql`,`gql`],mimetypes:[`application/graphql`],loader:()=>l(()=>import(`./graphql-fmXr3nnJ.js`),[])}),N({id:`handlebars`,extensions:[`.handlebars`,`.hbs`],aliases:[`Handlebars`,`handlebars`,`hbs`],mimetypes:[`text/x-handlebars-template`],loader:()=>l(()=>import(`./handlebars-CcWNDO6j.js`),__vite__mapDeps([3,1,2]))}),N({id:`hcl`,extensions:[`.tf`,`.tfvars`,`.hcl`],aliases:[`Terraform`,`tf`,`HCL`,`hcl`],loader:()=>l(()=>import(`./hcl-CpzslTdj.js`),[])}),N({id:`html`,extensions:[`.html`,`.htm`,`.shtml`,`.xhtml`,`.mdoc`,`.jsp`,`.asp`,`.aspx`,`.jshtm`],aliases:[`HTML`,`htm`,`html`,`xhtml`],mimetypes:[`text/html`,`text/x-jshtm`,`text/template`,`text/ng-template`],loader:()=>l(()=>import(`./html-CsOsdYiq.js`),__vite__mapDeps([4,1,2]))}),N({id:`ini`,extensions:[`.ini`,`.properties`,`.gitconfig`],filenames:[`config`,`.gitattributes`,`.gitconfig`,`.editorconfig`],aliases:[`Ini`,`ini`],loader:()=>l(()=>import(`./ini-rItnaP01.js`),[])}),N({id:`java`,extensions:[`.java`,`.jav`],aliases:[`Java`,`java`],mimetypes:[`text/x-java-source`,`text/x-java`],loader:()=>l(()=>import(`./java-BEtHBSE6.js`),[])}),N({id:`javascript`,extensions:[`.js`,`.es6`,`.jsx`,`.mjs`,`.cjs`],firstLine:`^#!.*\\bnode`,filenames:[`jakefile`],aliases:[`JavaScript`,`javascript`,`js`],mimetypes:[`text/javascript`],loader:()=>l(()=>import(`./javascript-DS8uVmM6.js`),__vite__mapDeps([5,6,1,2]))}),N({id:`julia`,extensions:[`.jl`],aliases:[`julia`,`Julia`],loader:()=>l(()=>import(`./julia-Bri6UV-V.js`),[])}),N({id:`kotlin`,extensions:[`.kt`,`.kts`],aliases:[`Kotlin`,`kotlin`],mimetypes:[`text/x-kotlin-source`,`text/x-kotlin`],loader:()=>l(()=>import(`./kotlin-BOotOW0E.js`),[])}),N({id:`less`,extensions:[`.less`],aliases:[`Less`,`less`],mimetypes:[`text/x-less`,`text/less`],loader:()=>l(()=>import(`./less-B9JPFI3C.js`),[])}),N({id:`lexon`,extensions:[`.lex`],aliases:[`Lexon`],loader:()=>l(()=>import(`./lexon-CfSJPG6W.js`),[])}),N({id:`lua`,extensions:[`.lua`],aliases:[`Lua`,`lua`],loader:()=>l(()=>import(`./lua-CsQS60Ue.js`),[])}),N({id:`liquid`,extensions:[`.liquid`,`.html.liquid`],aliases:[`Liquid`,`liquid`],mimetypes:[`application/liquid`],loader:()=>l(()=>import(`./liquid-ifDS2x9G.js`),__vite__mapDeps([7,1,2]))}),N({id:`m3`,extensions:[`.m3`,`.i3`,`.mg`,`.ig`],aliases:[`Modula-3`,`Modula3`,`modula3`,`m3`],loader:()=>l(()=>import(`./m3-D-oSqn_W.js`),[])}),N({id:`markdown`,extensions:[`.md`,`.markdown`,`.mdown`,`.mkdn`,`.mkd`,`.mdwn`,`.mdtxt`,`.mdtext`],aliases:[`Markdown`,`markdown`],loader:()=>l(()=>import(`./markdown-Cimd5fb3.js`),[])}),N({id:`mdx`,extensions:[`.mdx`],aliases:[`MDX`,`mdx`],loader:()=>l(()=>import(`./mdx-C0-QAkH3.js`),__vite__mapDeps([8,1,2]))}),N({id:`mips`,extensions:[`.s`],aliases:[`MIPS`,`MIPS-V`],mimetypes:[`text/x-mips`,`text/mips`,`text/plaintext`],loader:()=>l(()=>import(`./mips-CIPQ_RoX.js`),[])}),N({id:`msdax`,extensions:[`.dax`,`.msdax`],aliases:[`DAX`,`MSDAX`],loader:()=>l(()=>import(`./msdax-DauUninz.js`),[])}),N({id:`mysql`,extensions:[],aliases:[`MySQL`,`mysql`],loader:()=>l(()=>import(`./mysql-SOo6toE5.js`),[])}),N({id:`objective-c`,extensions:[`.m`],aliases:[`Objective-C`],loader:()=>l(()=>import(`./objective-c-FvmIjYaQ.js`),[])}),N({id:`pascal`,extensions:[`.pas`,`.p`,`.pp`],aliases:[`Pascal`,`pas`],mimetypes:[`text/x-pascal-source`,`text/x-pascal`],loader:()=>l(()=>import(`./pascal-DrH0SRf2.js`),[])}),N({id:`pascaligo`,extensions:[`.ligo`],aliases:[`Pascaligo`,`ligo`],loader:()=>l(()=>import(`./pascaligo-D-ptJ9y-.js`),[])}),N({id:`perl`,extensions:[`.pl`,`.pm`],aliases:[`Perl`,`pl`],loader:()=>l(()=>import(`./perl-oz_6vUea.js`),[])}),N({id:`pgsql`,extensions:[],aliases:[`PostgreSQL`,`postgres`,`pg`,`postgre`],loader:()=>l(()=>import(`./pgsql-DTj74zXo.js`),[])}),N({id:`php`,extensions:[`.php`,`.php4`,`.php5`,`.phtml`,`.ctp`],aliases:[`PHP`,`php`],mimetypes:[`application/x-php`],loader:()=>l(()=>import(`./php-nr791fC2.js`),[])}),N({id:`pla`,extensions:[`.pla`],loader:()=>l(()=>import(`./pla-CopQ2nXW.js`),[])}),N({id:`postiats`,extensions:[`.dats`,`.sats`,`.hats`],aliases:[`ATS`,`ATS/Postiats`],loader:()=>l(()=>import(`./postiats-43DmfD33.js`),[])}),N({id:`powerquery`,extensions:[`.pq`,`.pqm`],aliases:[`PQ`,`M`,`Power Query`,`Power Query M`],loader:()=>l(()=>import(`./powerquery-D3hlyOfw.js`),[])}),N({id:`powershell`,extensions:[`.ps1`,`.psm1`,`.psd1`],aliases:[`PowerShell`,`powershell`,`ps`,`ps1`],loader:()=>l(()=>import(`./powershell-DmHpPYUd.js`),[])}),N({id:`proto`,extensions:[`.proto`],aliases:[`protobuf`,`Protocol Buffers`],loader:()=>l(()=>import(`./protobuf-C531GsRP.js`),[])}),N({id:`pug`,extensions:[`.jade`,`.pug`],aliases:[`Pug`,`Jade`,`jade`],loader:()=>l(()=>import(`./pug-Z5eAx3Zn.js`),[])}),N({id:`python`,extensions:[`.py`,`.rpy`,`.pyw`,`.cpy`,`.gyp`,`.gypi`],aliases:[`Python`,`py`],firstLine:`^#!/.*\\bpython[0-9.-]*\\b`,loader:()=>l(()=>import(`./python-DIyzAYNS.js`),__vite__mapDeps([9,1,2]))}),N({id:`qsharp`,extensions:[`.qs`],aliases:[`Q#`,`qsharp`],loader:()=>l(()=>import(`./qsharp-DkqhCAOL.js`),[])}),N({id:`r`,extensions:[`.r`,`.rhistory`,`.rmd`,`.rprofile`,`.rt`],aliases:[`R`,`r`],loader:()=>l(()=>import(`./r-BwWrilGY.js`),[])}),N({id:`razor`,extensions:[`.cshtml`],aliases:[`Razor`,`razor`],mimetypes:[`text/x-cshtml`],loader:()=>l(()=>import(`./razor-8dcufk_L.js`),__vite__mapDeps([10,1,2]))}),N({id:`redis`,extensions:[`.redis`],aliases:[`redis`],loader:()=>l(()=>import(`./redis-ClamHrr6.js`),[])}),N({id:`redshift`,extensions:[],aliases:[`Redshift`,`redshift`],loader:()=>l(()=>import(`./redshift-DT7zqm-g.js`),[])}),N({id:`restructuredtext`,extensions:[`.rst`],aliases:[`reStructuredText`,`restructuredtext`],loader:()=>l(()=>import(`./restructuredtext-BYgofb2h.js`),[])}),N({id:`ruby`,extensions:[`.rb`,`.rbx`,`.rjs`,`.gemspec`,`.pp`],filenames:[`rakefile`,`Gemfile`],aliases:[`Ruby`,`rb`],loader:()=>l(()=>import(`./ruby-DezsRK8O.js`),[])}),N({id:`rust`,extensions:[`.rs`,`.rlib`],aliases:[`Rust`,`rust`],loader:()=>l(()=>import(`./rust-DdL9SqIa.js`),[])}),N({id:`sb`,extensions:[`.sb`],aliases:[`Small Basic`,`sb`],loader:()=>l(()=>import(`./sb-CcwsVR0C.js`),[])}),N({id:`scala`,extensions:[`.scala`,`.sc`,`.sbt`],aliases:[`Scala`,`scala`,`SBT`,`Sbt`,`sbt`,`Dotty`,`dotty`],mimetypes:[`text/x-scala-source`,`text/x-scala`,`text/x-sbt`,`text/x-dotty`],loader:()=>l(()=>import(`./scala-DHpiXF5c.js`),[])}),N({id:`scheme`,extensions:[`.scm`,`.ss`,`.sch`,`.rkt`],aliases:[`scheme`,`Scheme`],loader:()=>l(()=>import(`./scheme-BeGwcela.js`),[])}),N({id:`scss`,extensions:[`.scss`],aliases:[`Sass`,`sass`,`scss`],mimetypes:[`text/x-scss`,`text/scss`],loader:()=>l(()=>import(`./scss-gp-XZpBa.js`),[])}),N({id:`shell`,extensions:[`.sh`,`.bash`],aliases:[`Shell`,`sh`],loader:()=>l(()=>import(`./shell-CC2rA5mh.js`),[])}),N({id:`sol`,extensions:[`.sol`],aliases:[`sol`,`solidity`,`Solidity`],loader:()=>l(()=>import(`./solidity-BEEn4gHE.js`),[])}),N({id:`aes`,extensions:[`.aes`],aliases:[`aes`,`sophia`,`Sophia`],loader:()=>l(()=>import(`./sophia-CRfGWb83.js`),[])}),N({id:`sparql`,extensions:[`.rq`],aliases:[`sparql`,`SPARQL`],loader:()=>l(()=>import(`./sparql-D_Lu-MrJ.js`),[])}),N({id:`sql`,extensions:[`.sql`],aliases:[`SQL`],loader:()=>l(()=>import(`./sql-NEE52Syq.js`),[])}),N({id:`st`,extensions:[`.st`,`.iecst`,`.iecplc`,`.lc3lib`,`.TcPOU`,`.TcDUT`,`.TcGVL`,`.TcIO`],aliases:[`StructuredText`,`scl`,`stl`],loader:()=>l(()=>import(`./st-DbInun42.js`),[])}),N({id:`swift`,aliases:[`Swift`,`swift`],extensions:[`.swift`],mimetypes:[`text/swift`],loader:()=>l(()=>import(`./swift-Bxkupp3x.js`),[])}),N({id:`systemverilog`,extensions:[`.sv`,`.svh`],aliases:[`SV`,`sv`,`SystemVerilog`,`systemverilog`],loader:()=>l(()=>import(`./systemverilog-Bz4Y3fRF.js`),[])}),N({id:`verilog`,extensions:[`.v`,`.vh`],aliases:[`V`,`v`,`Verilog`,`verilog`],loader:()=>l(()=>import(`./systemverilog-Bz4Y3fRF.js`),[])}),N({id:`tcl`,extensions:[`.tcl`],aliases:[`tcl`,`Tcl`,`tcltk`,`TclTk`,`tcl/tk`,`Tcl/Tk`],loader:()=>l(()=>import(`./tcl-DISqw1ZD.js`),[])}),N({id:`twig`,extensions:[`.twig`],aliases:[`Twig`,`twig`],mimetypes:[`text/x-twig`],loader:()=>l(()=>import(`./twig-De2hgUGE.js`),[])}),N({id:`typescript`,extensions:[`.ts`,`.tsx`,`.cts`,`.mts`],aliases:[`TypeScript`,`ts`,`typescript`],mimetypes:[`text/typescript`],loader:()=>l(()=>import(`./typescript-BmMKbpGz.js`),__vite__mapDeps([11,6,1,2]))}),N({id:`typespec`,extensions:[`.tsp`],aliases:[`TypeSpec`],loader:()=>l(()=>import(`./typespec-BDlM0cWx.js`),[])}),N({id:`vb`,extensions:[`.vb`],aliases:[`Visual Basic`,`vb`],loader:()=>l(()=>import(`./vb-DV3o63ZY.js`),[])}),N({id:`wgsl`,extensions:[`.wgsl`],aliases:[`WebGPU Shading Language`,`WGSL`,`wgsl`],loader:()=>l(()=>import(`./wgsl-DpFanUEy.js`),[])}),N({id:`xml`,extensions:[`.xml`,`.xsd`,`.dtd`,`.ascx`,`.csproj`,`.config`,`.props`,`.targets`,`.wxi`,`.wxl`,`.wxs`,`.xaml`,`.svg`,`.svgz`,`.opf`,`.xslt`,`.xsl`],firstLine:`(\\<\\?xml.*)|(\\<svg)|(\\<\\!doctype\\s+svg)`,aliases:[`XML`,`xml`],mimetypes:[`text/xml`,`application/xml`,`application/xaml+xml`,`application/xml-dtd`],loader:()=>l(()=>import(`./xml-pt25-HDV.js`),__vite__mapDeps([12,1,2]))}),N({id:`yaml`,extensions:[`.yaml`,`.yml`],aliases:[`YAML`,`yaml`,`YML`,`yml`],mimetypes:[`application/x-yaml`,`text/x-yaml`],loader:()=>l(()=>import(`./yaml-BI_CPO5a.js`),__vite__mapDeps([13,1,2]))});var v1=class{constructor(e,t,n){this._onDidChange=new s,this._languageId=e,this.setOptions(t),this.setModeConfiguration(n)}get onDidChange(){return this._onDidChange.event}get languageId(){return this._languageId}get modeConfiguration(){return this._modeConfiguration}get diagnosticsOptions(){return this.options}get options(){return this._options}setOptions(e){this._options=e||Object.create(null),this._onDidChange.fire(this)}setDiagnosticsOptions(e){this.setOptions(e)}setModeConfiguration(e){this._modeConfiguration=e||Object.create(null),this._onDidChange.fire(this)}},y1={validate:!0,lint:{compatibleVendorPrefixes:`ignore`,vendorPrefix:`warning`,duplicateProperties:`warning`,emptyRules:`warning`,importStatement:`ignore`,boxModel:`ignore`,universalSelector:`ignore`,zeroUnits:`ignore`,fontFaceProperties:`warning`,hexColorLength:`error`,argumentsInColorFunction:`error`,unknownProperties:`warning`,ieHack:`ignore`,unknownVendorSpecificProperties:`ignore`,propertyIgnoredDueToDisplay:`warning`,important:`ignore`,float:`ignore`,idSelector:`ignore`},data:{useDefaultDataProvider:!0},format:{newlineBetweenSelectors:!0,newlineBetweenRules:!0,spaceAroundSelectorSeparator:!1,braceStyle:`collapse`,maxPreserveNewLines:void 0,preserveNewLines:!0}},b1={completionItems:!0,hovers:!0,documentSymbols:!0,definitions:!0,references:!0,documentHighlights:!0,rename:!0,colors:!0,foldingRanges:!0,diagnostics:!0,selectionRanges:!0,documentFormattingEdits:!0,documentRangeFormattingEdits:!0},x1=new v1(`css`,y1,b1),S1=new v1(`scss`,y1,b1),C1=new v1(`less`,y1,b1);function w1(){return l(()=>import(`./cssMode-BtQ_v--S.js`),__vite__mapDeps([14,15,1,2,16,17,18]))}o.onLanguage(`less`,()=>{w1().then(e=>e.setupMode(C1))}),o.onLanguage(`scss`,()=>{w1().then(e=>e.setupMode(S1))}),o.onLanguage(`css`,()=>{w1().then(e=>e.setupMode(x1))});var T1=class{constructor(e,t,n){this._onDidChange=new s,this._languageId=e,this.setOptions(t),this.setModeConfiguration(n)}get onDidChange(){return this._onDidChange.event}get languageId(){return this._languageId}get options(){return this._options}get modeConfiguration(){return this._modeConfiguration}setOptions(e){this._options=e||Object.create(null),this._onDidChange.fire(this)}setModeConfiguration(e){this._modeConfiguration=e||Object.create(null),this._onDidChange.fire(this)}},E1={format:{tabSize:4,insertSpaces:!1,wrapLineLength:120,unformatted:`default": "a, abbr, acronym, b, bdo, big, br, button, cite, code, dfn, em, i, img, input, kbd, label, map, object, q, samp, select, small, span, strong, sub, sup, textarea, tt, var`,contentUnformatted:`pre`,indentInnerHtml:!1,preserveNewLines:!0,maxPreserveNewLines:void 0,indentHandlebars:!1,endWithNewline:!1,extraLiners:`head, body, /html`,wrapAttributes:`auto`},suggest:{},data:{useDefaultDataProvider:!0}};function e0(e){return{completionItems:!0,hovers:!0,documentSymbols:!0,links:!0,documentHighlights:!0,rename:!0,colors:!0,foldingRanges:!0,selectionRanges:!0,diagnostics:e===t0,documentFormattingEdits:e===t0,documentRangeFormattingEdits:e===t0}}var t0=`html`,n0=`handlebars`,r0=`razor`;i0(t0,E1,e0(t0)).defaults,i0(n0,E1,e0(n0)).defaults,i0(r0,E1,e0(r0)).defaults;function i0(e,t=E1,n=e0(e)){let r=new T1(e,t,n),i,a=o.onLanguage(e,async()=>{i=(await l(()=>import(`./htmlMode-DZJuvCqc.js`),__vite__mapDeps([19,15,1,2,16,17,18]))).setupMode(r)});return{defaults:r,dispose(){a.dispose(),i?.dispose(),i=void 0}}}var a0=new class{constructor(e,t,n){this._onDidChange=new s,this._languageId=e,this.setDiagnosticsOptions(t),this.setModeConfiguration(n)}get onDidChange(){return this._onDidChange.event}get languageId(){return this._languageId}get modeConfiguration(){return this._modeConfiguration}get diagnosticsOptions(){return this._diagnosticsOptions}setDiagnosticsOptions(e){this._diagnosticsOptions=e||Object.create(null),this._onDidChange.fire(this)}setModeConfiguration(e){this._modeConfiguration=e||Object.create(null),this._onDidChange.fire(this)}}(`json`,{validate:!0,allowComments:!0,schemas:[],enableSchemaRequest:!1,schemaRequest:`warning`,schemaValidation:`warning`,comments:`error`,trailingCommas:`error`},{documentFormattingEdits:!0,documentRangeFormattingEdits:!0,completionItems:!0,hovers:!0,documentSymbols:!0,tokens:!0,colors:!0,foldingRanges:!0,diagnostics:!0,selectionRanges:!0});o.register({id:`json`,extensions:[`.json`,`.bowerrc`,`.jshintrc`,`.jscsrc`,`.eslintrc`,`.babelrc`,`.har`],aliases:[`JSON`,`json`],mimetypes:[`application/json`]}),o.onLanguage(`json`,()=>{l(()=>import(`./jsonMode-6iBB6DJ-.js`),__vite__mapDeps([20,15,1,2,16,17,18])).then(e=>e.setupMode(a0))});var o0=`__monacoFindWidgetTabIndexPatchApplied`,s0=`__monacoFindWidgetOriginalTabIndex`;function c0(e,t){let n=e?._domNode;if(!n)return;let r=n.querySelectorAll(`input, textarea, [tabindex], [role="button"], [role="checkbox"]`);for(let e of r)if(e instanceof HTMLElement){if(t){if(!(s0 in e.dataset))continue;let t=e.dataset[s0];t===``?e.removeAttribute(`tabindex`):e.tabIndex=Number(t),delete e.dataset[s0]}else s0 in e.dataset||(e.dataset[s0]=e.getAttribute(`tabindex`)??``),e.tabIndex=-1}}if(!c[o0]){let e=c.prototype._reveal,t=c.prototype._hide;c.prototype._reveal=function(...t){e.apply(this,t),c0(this,!0)},c.prototype._hide=function(...e){t.apply(this,e),c0(this,!1)},c[o0]=!0}var l0=class{ready;worker;pending=new Map;nextRequestId=1;resolveReady;rejectReady;terminalError;analysisInFlight=!1;queuedAnalysis;constructor(){this.ready=new Promise((e,t)=>{this.resolveReady=e,this.rejectReady=t}),this.worker=new Worker(new URL(`/celox/playground/assets/celox-compiler-worker-DXT3W-3i.js`,``+import.meta.url),{type:`module`}),this.worker.addEventListener(`message`,e=>{this.handleMessage(e.data)}),this.worker.addEventListener(`error`,e=>{this.fail(Error(e.message||`Celox compiler worker failed`))}),this.worker.addEventListener(`messageerror`,()=>{this.fail(Error(`Celox compiler worker sent an invalid message`))})}async genTsFromSource(e){return this.request({type:`genTsFromSource`,sources:e})}genTsFromSourceLatest(e){return new Promise((t,n)=>{let r={resolve:t,reject:n};this.analysisInFlight?this.queuedAnalysis?(this.queuedAnalysis.sources=e,this.queuedAnalysis.waiters.push(r)):this.queuedAnalysis={sources:e,waiters:[r]}:(this.analysisInFlight=!0,this.runAnalysis({sources:e,waiters:[r]}))})}async compile(e,t,n){return this.request({type:`compile`,sources:e,top:t,fourState:n.fourState})}async request(e){if(this.terminalError||(await this.ready,this.terminalError))throw this.terminalError;let t=this.nextRequestId++,n=new Promise((e,n)=>{this.pending.set(t,{resolve:e,reject:n})});return this.worker.postMessage({...e,id:t}),n}async runAnalysis(e){try{let t=await this.genTsFromSource(e.sources);for(let n of e.waiters)n.resolve(t)}catch(t){let n=t instanceof Error?t:Error(String(t));for(let t of e.waiters)t.reject(n)}finally{let e=this.queuedAnalysis;this.queuedAnalysis=void 0,e?this.runAnalysis(e):this.analysisInFlight=!1}}handleMessage(e){if(e.type===`ready`){this.resolveReady();return}if(e.type===`initError`){this.fail(Error(e.error));return}let t=this.pending.get(e.id);t&&(this.pending.delete(e.id),e.type===`result`?t.resolve(e.value):t.reject(Error(e.error)))}fail(e){if(!this.terminalError){this.terminalError=e,this.rejectReady(e);for(let t of this.pending.values())t.reject(e);this.pending.clear()}}};function u0(e){return/\.svh?$/i.test(e)}function d0(e){return e.endsWith(`.veryl`)}function f0(e){return u0(e)||d0(e)}function p0(e){let t=[],n=/(?:^|\s)(?:module|macromodule)\s+([A-Za-z_][\w]*)/gm,r=h0(e),i;for(;(i=n.exec(r))!==null;)t.push(i[1]);return t}function m0(e,t,n){let r=new Set,i=e=>{let t=e.replace(/\\/g,`/`).replace(/^\.\//,``);r.add(t);let n=t.lastIndexOf(`.`);if(n>0){let e=t.slice(n+1);r.add(`${t.slice(0,n)}.d.${e}.ts`)}};n&&i(n);for(let n of t)p0(n.content).includes(e)&&i(n.path);for(let t of[`veryl`,`sv`,`svh`])i(`src/${e}.${t}`);return[...r]}function h0(e){return e.replace(/\/\*[\s\S]*?\*\//g,` `).replace(/\/\/[^\n]*/g,` `)}function g0(e){let t=[],n=0,r=0;for(let i=0;i<e.length;i++){let a=e[i];a===`(`||a===`[`||a===`{`?n++:a===`)`||a===`]`||a===`}`?n--:a===`,`&&n===0&&(t.push(e.slice(r,i)),r=i+1)}return t.push(e.slice(r)),t.map(e=>e.trim()).filter(Boolean)}function _0(e,t){let n=0;for(let r=t;r<e.length;r++)if(e[r]===`(`)n++;else if(e[r]===`)`&&--n===0)return{text:e.slice(t+1,r),end:r};return null}function v0(e){if(!e)return 1;let t=e.match(/^\[\s*(-?\d+)\s*:\s*(-?\d+)\s*\]$/);return t?Math.abs(Number(t[1])-Number(t[2]))+1:1}function y0(e){return e===`string`?`string`:e===`bit`||e===`int`?`bit`:`logic`}function b0(e,t){let n=e.trim();if(!n)return null;let r=n.indexOf(`=`);r>=0&&(n=n.slice(0,r).trim());let i=t?{...t}:{direction:`input`,kind:`logic`,width:1},a=n.match(/^(input|output|inout|ref)\b\s*/);a&&(i.direction=a[1],n=n.slice(a[0].length)),n=n.replace(/^(?:wire|tri|uwire|var)\b\s*/,``);let o=n.match(/^(logic|reg|bit|integer|int|time|string)\b\s*(?:signed|unsigned)?\s*/);o?(i.kind=y0(o[1]),n=n.slice(o[0].length)):n=n.replace(/^(?:signed|unsigned)\b\s*/,``);let s=n.match(/^(\[[^\]]*\](?:\s*\[[^\]]*\])?)\s*/);s&&(i.width=v0(s[1].trim().split(/\s+/)[0]),n=n.slice(s[0].length));let c=n.match(/^([A-Za-z_][\w]*)/);return c?{name:c[1],shape:i,isArray:/^\s*\[/.test(n.slice(c[0].length))}:null}function x0(e,t){let n=e.kind===`logic`;return{direction:e.direction===`ref`?`inout`:e.direction,kind:e.kind,width:e.width,...t?{isArray:t}:{},is4state:n}}function S0(e){let t={},n=h0(e),r=n.match(/(?:module|macromodule)\s+[A-Za-z_][\w]*/);if(!r||r.index===void 0)return t;let i=r.index+r[0].length,a=n.slice(i).match(/^\s*#\s*\(/);if(a){let e=_0(n,i+a[0].length-1);e&&(i=e.end+1)}let o=n.indexOf(`(`,i);if(o<0)return t;let s=_0(n,o);if(!s)return t;let c=null;for(let e of g0(s.text)){let n=b0(e,c);n&&(c=n.shape,t[n.name]=x0(n.shape,n.isArray))}let l=n.slice(s.end+1),u=/\b(input|output|inout)\s+(?:(?:wire|tri|var)\s+)?(logic|reg|bit|integer|int|time|string)?\s*(?:signed|unsigned)?\s*(\[[^\]]*\])?\s*([^;]+);/g,d;for(;(d=u.exec(l))!==null;)for(let e of g0(d[4])){let n=e.match(/^([A-Za-z_][\w]*)/)?.[1];if(!n)continue;let r=y0(d[2]);t[n]=x0({direction:d[1],kind:r,width:v0(d[3])},/^\s*\[/.test(e.slice(n.length)))}return t}function C0(e,t){let n=e;for(let e of t){let t=n[e];if(t!==void 0)return t}throw Error(`Missing Monaco enum value for ${t.join(` / `)}`)}var w0=[`es2022`,`es2020.bigint`,`dom`,`dom.iterable`],T0=`file:///node_modules/@celox-sim/celox`;function E0(e){return e.replace(/from\s+["']\.\/([\w-]+)\.js["']/g,`from "@celox-sim/celox/$1"`)}function ev(e){let t=[];for(let[n,r]of Object.entries(e)){let e=/([\w-]+)\.d\.ts$/.exec(n)?.[1];if(!e)continue;let i=E0(r);t.push({content:i,filePath:`${T0}/dist/${e}.d.ts`}),t.push({content:i,filePath:`${T0}/${e}.d.ts`})}return t}var tv=Symbol.for(`veryl:X`),nv=Symbol.for(`veryl:Z`);function rv(e,t){return{__fourState:!0,value:BigInt(e),mask:BigInt(t)}}var iv=0xffffffff;function av(e,t){if(!Number.isInteger(e)||e<0||e>iv)throw RangeError(`${t} ${e} must be an integer between 0 and ${iv}`)}function ov(e,t){if(av(e,`Event ID`),!t.has(e)){let n=[...t].sort((e,t)=>e-t).join(`, `);throw RangeError(`Unknown event ID ${e}. Available IDs: ${n||`(none)`}`)}}function sv(e,t,n){let r,i,a=!1;if(typeof t==`object`&&t?(r=t.id,i=n??1,a=!0):typeof t==`number`&&n!==void 0?(r=t,i=n,a=!0):(r=e.defaultEventId,i=typeof t==`number`?t:n??1),av(i,`Tick count`),a)ov(r,e.knownEventIds);else if(i>0){if(e.knownEventIds.size===0)throw Error(`Simulator has no events to tick`);ov(r,e.knownEventIds)}e.flushDirty();for(let t=0;t<i;t++)e.tickOne(r)}function cv(e,t){let n=new Uint8Array(e.buffer);for(let[e,r]of t)n.fill(255,e,e+r*2)}function lv(e,t,n,r){let i=n===tv,a=n===nv,o=typeof n==`object`&&!!n&&n.__fourState===!0;if((i||a||o)&&(!r||!t.is_4state))throw Error(`Cannot assign a 4-state value in 2-state mode`);let s=(1n<<BigInt(t.width))-1n,c,l;i?l=c=s:a?(c=0n,l=s):o?(c=n.value&s,l=n.mask&s):(c=BigInt(n)&s,l=0n);for(let n=0;n<t.byte_size;n++)e.setUint8(t.offset+n,Number(c&255n)),c>>=8n;if(t.is_4state)for(let n=0;n<t.byte_size;n++)e.setUint8(t.offset+t.byte_size+n,Number(l&255n)),l>>=8n}function uv(e){return typeof e==`object`&&!!e&&e.__fourState===!0}function dv(e,t,n){if(n<=8){let r=e.getUint8(t);return n===8?r:r&(1<<n)-1}if(n<=16){let r=e.getUint16(t,!0);return n===16?r:r&(1<<n)-1}if(n<=24){let r=e.getUint16(t,!0)|e.getUint8(t+2)<<16;return n===24?r:(r&(1<<n)-1)>>>0}if(n<=32){let r=e.getUint32(t,!0);return n===32?r:(r&(1<<n)-1)>>>0}let r=e.getUint32(t,!0),i;return i=n<=40?e.getUint8(t+4):n<=48?e.getUint16(t+4,!0):e.getUint16(t+4,!0)|e.getUint8(t+6)<<16,r+(i&(1<<n-32)-1)*4294967296}function fv(e,t,n,r){if(n<=8)e.setUint8(t,r&(1<<n)-1);else if(n<=16)e.setUint16(t,r&(1<<n)-1,!0);else if(n<=24){let i=(r&(1<<n)-1)>>>0;e.setUint16(t,i&65535,!0),e.setUint8(t+2,i>>>16&255)}else if(n<=32)e.setUint32(t,r>>>0,!0);else{let i=Math.floor(r/4294967296)&(1<<n-32)-1;e.setUint32(t,r>>>0,!0),n<=40?e.setUint8(t+4,i&255):n<=48?e.setUint16(t+4,i&65535,!0):(e.setUint16(t+4,i&65535,!0),e.setUint8(t+6,i>>>16&255))}}function pv(e,t,n){let r=0n,i=Math.floor(n/8);for(let n=0;n<i;n++){let i=e.getBigUint64(t+n*8,!0);r|=i<<BigInt(n*64)}let a=n%8;if(a>0){let n=t+i*8;for(let t=0;t<a;t++)r|=BigInt(e.getUint8(n+t))<<BigInt(i*64+t*8)}return r}function mv(e,t,n,r){let i=Math.floor(n/8);for(let n=0;n<i;n++)e.setBigUint64(t+n*8,r&18446744073709551615n,!0),r>>=64n;let a=n%8;if(a>0){let n=t+i*8;for(let t=0;t<a;t++)e.setUint8(n+t,Number(r&255n)),r>>=8n}}function hv(e,t,n){let r=BigInt.asUintN(t.width,typeof n==`bigint`?n:BigInt(n));t.width<=53?fv(e,t.offset,t.width,Number(r)):mv(e,t.offset,t.byteSize,r)}function gv(e,t,n,r,i,a){let o=new DataView(e),s=Object.create(null);for(let[e,a]of Object.entries(n)){if(a.type===`clock`)continue;if(a.interface){let n=xv(o,t,a.interface,e,r,i);Object.defineProperty(s,e,{value:n,enumerable:!0,configurable:!1,writable:!1});continue}let n=t[e];if(n){if(a.arrayDims&&a.arrayDims.length>0){let t=ey(o,n,a,r,i);Object.defineProperty(s,e,{value:t,enumerable:!0,configurable:!1,writable:!1})}else bv(s,e,o,n,a,r,i)}}if(a){for(let[t,n]of Object.entries(a.children))if(n.length===1&&!n[0].indexed&&(n[0].index??0)===0){let a=_v(e,n[0],r,i);Object.defineProperty(s,t,{value:a,enumerable:!0,configurable:!1,writable:!1})}else if(n.length>0){let a=[];n.forEach((t,n)=>{a[t.index??n]=_v(e,t,r,i)}),Object.defineProperty(s,t,{value:a,enumerable:!0,configurable:!1,writable:!1})}}return s}function _v(e,t,n,r){let i=new DataView(e),a=Object.create(null);for(let[e,o]of Object.entries(t.ports)){if(o.type===`clock`)continue;if(o.interface){let s=xv(i,t.forDut,o.interface,e,n,r);Object.defineProperty(a,e,{value:s,enumerable:!0,configurable:!1,writable:!1});continue}let s=t.forDut[e];if(s){if(o.arrayDims&&o.arrayDims.length>0){let t=ey(i,s,o,n,r);Object.defineProperty(a,e,{value:t,enumerable:!0,configurable:!1,writable:!1})}else bv(a,e,i,s,o,n,r)}}for(let[i,o]of Object.entries(t.children))if(o.length===1&&!o[0].indexed&&(o[0].index??0)===0){let t=_v(e,o[0],n,r);Object.defineProperty(a,i,{value:t,enumerable:!0,configurable:!1,writable:!1})}else if(o.length>0){let t=[];o.forEach((i,a)=>{t[i.index??a]=_v(e,i,n,r)}),Object.defineProperty(a,i,{value:t,enumerable:!0,configurable:!1,writable:!1})}return a}function vv(e,t){if(!e.decodeString)throw Error(`String signals require string support in the addon`);return e.decodeString(Number(t))}function yv(e,t){if(typeof t!=`string`)throw TypeError(`Expected a SystemVerilog string value`);if(!e.encodeString)throw Error(`String signals require string support in the addon`);return BigInt(e.encodeString(t))}function bv(e,t,n,r,i,a,o){let s=i?.direction===`output`,c=i?.direction===`input`,l=()=>{if(o.disposed)throw Error(`Simulator has been disposed`);return o.dirty&&!c&&(a.evalComb(),o.dirty=!1),function(e,t){return t.width<=53?BigInt(dv(e,t.offset,t.width)):BigInt.asUintN(t.width,pv(e,t.offset,t.byteSize))}(n,r)},u=()=>{if(o.disposed)throw Error(`Simulator has been disposed`);if(s)throw Error(`Cannot write to output port '${t}'`)};r.typeKind===`string`?Object.defineProperty(e,t,{get:()=>vv(a,l()),set(e){u(),hv(n,r,yv(a,e)),o.dirty=!0,o.written=!0},enumerable:!0}):Object.defineProperty(e,t,{get:l,set(e){if(u(),e===Symbol.for(`veryl:X`)){if(!r.is4state)throw Error(`Port '${t}' is not 4-state; cannot assign X`);(function(e,t){let n=(1n<<BigInt(t.width))-1n;hv(e,t,n),hv(e,{offset:t.offset+t.byteSize,width:t.width,byteSize:t.byteSize,is4state:!1,direction:t.direction},n)})(n,r)}else if(e===Symbol.for(`veryl:Z`)){if(!r.is4state)throw Error(`Port '${t}' is not 4-state; cannot assign Z`);(function(e,t){hv(e,t,0n);let n=(1n<<BigInt(t.width))-1n;hv(e,{offset:t.offset+t.byteSize,width:t.width,byteSize:t.byteSize,is4state:!1,direction:t.direction},n)})(n,r)}else if(uv(e)){if(!r.is4state)throw Error(`Port '${t}' is not 4-state; cannot assign FourState`);(function(e,t,n){hv(e,t,n.value),hv(e,{offset:t.offset+t.byteSize,width:t.width,byteSize:t.byteSize,is4state:!1,direction:t.direction},n.mask)})(n,r,e)}else hv(n,r,typeof e==`bigint`?e:BigInt(e)),r.is4state&&hv(n,{offset:r.offset+r.byteSize,width:r.width,byteSize:r.byteSize,is4state:!1,direction:r.direction},0n);o.dirty=!0,o.written=!0},enumerable:!0,configurable:!1})}function xv(e,t,n,r,i,a){let o=Object.create(null);for(let[s,c]of Object.entries(n)){let n=`${r}.${s}`,l=t[n];if(l){if(c.interface){let r=xv(e,t,c.interface,n,i,a);Object.defineProperty(o,s,{value:r,enumerable:!0,configurable:!1,writable:!1})}else if(c.arrayDims&&c.arrayDims.length>0){let t=ey(e,l,c,i,a);Object.defineProperty(o,s,{value:t,enumerable:!0,configurable:!1,writable:!1})}else bv(o,s,e,l,c,i,a)}}return o}function Sv(e,t,n,r,i){let a=r*n,o=t+(a>>3),s=a&7,c=(1<<n)-1,l=i&c,u=e.getUint8(o);if(e.setUint8(o,u&~(c<<s&255)|l<<s&255),s+n>8){let t=8-s,n=e.getUint8(o+1),r=c>>t;e.setUint8(o+1,n&~r|l>>t)}}function Cv(e,t,n,r){let i=r*n,a=t+(i>>3),o=i&7,s=o+n+7>>3,c=0n;for(let t=0;t<s;t++)c|=BigInt(e.getUint8(a+t))<<BigInt(t*8);return(c>>=BigInt(o))&(1n<<BigInt(n))-1n}function wv(e,t,n,r,i){let a=r*n,o=t+(a>>3),s=a&7,c=s+n+7>>3,l=0n;for(let t=0;t<c;t++)l|=BigInt(e.getUint8(o+t))<<BigInt(t*8);let u=(1n<<BigInt(n))-1n,d=u<<BigInt(s);l=l&~d|(i&u)<<BigInt(s);for(let t=0;t<c;t++)e.setUint8(o+t,Number(l>>BigInt(t*8)&255n))}function Tv(e,t,n,r){let i=t.offset,a=(1n<<BigInt(n))-1n;if(t.arrayElementStride!==void 0&&t.arrayPlaneSize!==void 0){let r=t.arrayElementStride,o=Math.ceil(n/8),s=t.arrayPlaneSize,c=(e,t)=>i+(t?s:0)+e*r;return{read(t,n){return pv(e,c(t,n),o)&a},write(t,n,r){mv(e,c(t,n),o,r&a)}}}let o=Math.ceil(r*n/8),s=e=>i+(e?o:0);if(n<8)return{read(t,r){return BigInt(function(e,t,n,r){let i=r*n,a=t+(i>>3),o=i&7,s=(1<<n)-1;return o+n<=8?e.getUint8(a)>>o&s:(e.getUint8(a)|e.getUint8(a+1)<<8)>>o&s}(e,s(r),n,t))},write(t,r,i){Sv(e,s(r),n,t,Number(i&a))}};if(n%8!=0)return{read(t,r){return Cv(e,s(r),n,t)},write(t,r,i){wv(e,s(r),n,t,i)}};let c=n/8,l=n===8||n===16||n===32,u=(e,t)=>s(t)+e*c;return{read(t,r){let i=u(t,r);return l?BigInt(dv(e,i,n)):pv(e,i,c)&a},write(t,r,i){let o=u(t,r),s=i&a;l?fv(e,o,n,Number(s)):mv(e,o,c,s)}}}function Ev(e,t){if(!Number.isInteger(e)||e<0||e>=t)throw RangeError(`Array index ${e} is out of bounds for length ${t}`)}function ey(e,t,n,r,i){let a=n.arrayDims,o=n.width,s=a.reduce((e,t)=>e*t,1),c=n.direction===`output`,l=n.direction===`input`,u=t.is4state,d=(1n<<BigInt(o))-1n,f=Tv(e,t,o,s),p=e=>{if(i.disposed)throw Error(`Simulator has been disposed`);return Ev(e,s),i.dirty&&!l&&(r.evalComb(),i.dirty=!1),f.read(e,!1)},m=e=>{if(i.disposed)throw Error(`Simulator has been disposed`);if(Ev(e,s),c)throw Error(`Cannot write to output array port`)};return t.typeKind===`string`?{length:s,at:e=>vv(r,p(e)),set(e,t){m(e),f.write(e,!1,yv(r,t)),i.dirty=!0,i.written=!0}}:{length:s,at:p,set(e,t){if(m(e),t===Symbol.for(`veryl:X`)){if(!u)throw Error(`Array port is not 4-state; cannot assign X`);f.write(e,!1,d),f.write(e,!0,d)}else if(t===Symbol.for(`veryl:Z`)){if(!u)throw Error(`Array port is not 4-state; cannot assign Z`);f.write(e,!1,0n),f.write(e,!0,d)}else if(uv(t)){if(!u)throw Error(`Array port is not 4-state; cannot assign FourState`);f.write(e,!1,t.value),f.write(e,!0,t.mask)}else{let n=typeof t==`bigint`?t:BigInt(t);f.write(e,!1,n),u&&f.write(e,!0,0n)}i.dirty=!0,i.written=!0}}}function ty(e,t){let n=new Map;return r=>{if(n.has(r))return n.get(r);let i=e(r),a;if(i){let e=t(r,`evalOnly`),n=t(r,`apply`);a=e&&n?{evalApply:i,evalOnly:e,apply:n}:{evalApply:i}}return n.set(r,a),a}}var ny=2;function ry(e,t,n){let r=(t&n&ny)!==0;switch(e){case`posedge`:return t!==1&&n!==0&&!r;case`negedge`:return t!==0&&n!==1&&!r;default:return t!==n}}var iy=class{memory;plans;eventNames;kernels;evalComb;constructor(e,t,n,r,i){this.memory=e,this.plans=t,this.eventNames=new Map(Object.entries(n).map(([e,t])=>[t,e])),this.kernels=r,this.evalComb=i}hasDerived(e){let t=this.plan(e);return!!t&&(t.domains.length>0||t.gated.length>0)}activeEdgeIsRising(e){return this.plan(e)?.edge!==`negedge`}tick(e){let t=this.name(e),n=this.plan(e);if(!n){this.evalComb(),this.kernels(t)?.evalApply(),this.evalComb();return}let r=n.edge!==`negedge`,i=this.edges([e],[r]);(i=this.edges([e],[!r],!i))||this.evalComb()}edges(e,t,n=!0){let r=[],i=[],a=[],o=[],s=!1,c=!1;if(e.forEach((e,n)=>{let l=this.name(e),u=this.plan(e);if(!u)return;let d=+!!t[n],f=this.level(u.signal);if(f===d||i.some(e=>e.signal.offset===u.signal.offset))return;s=!0,c||=u.combRead,this.setLevel(u.signal,d);let p={signal:u.signal,from:f,to:d};if((u.edge===`any`||u.edge===`posedge`==(d===1))&&r.push(l),u.gated.length>0){i.push(p);for(let e of u.gated)o.some(([t])=>t.event===e.event)||o.push([e,i.length-1])}for(let e of u.domains)a.some(t=>t.event===e.event)||a.push(e)}),!s)return!n;let l=e=>!r.includes(e.event);return this.run(r,a.filter(l),o.filter(([e])=>l(e)),i,{settle:n||c,persist:!0})||!n&&!c}run(e,t,n,r,i){let a=t.map(e=>({domain:e,was:this.level(e.signal),fired:!1}));if(n.length===0)return e.length!==0&&(this.fire(e,i.settle),this.evalComb(),this.rounds(a),!0);let o=i.persist?[]:r.map(e=>this.saveLevel(e.signal)),s=!1;for(let e of r)this.level(e.signal)!==e.from&&(this.setLevel(e.signal,e.from),s=!0);(s||i.settle)&&this.evalComb();let c=n.map(([e])=>this.level(e.signal));for(let e of r)this.setLevel(e.signal,e.to);this.evalComb();let l=n.map(([e],t)=>{let n=this.level(e.signal);return{domain:e,was:n,fired:ry(e.edge,c[t]??n,n)}});return this.fire([...e,...l.filter(e=>e.fired).map(e=>e.domain.event)],!1),this.evalComb(),this.rounds([...a,...l]),i.persist||(r.forEach((e,t)=>{this.restoreLevel(e.signal,o[t]??[0,0])}),this.evalComb()),!0}rounds(e){for(;;){let t=e.filter(e=>!e.fired&&ry(e.domain.edge,e.was,this.level(e.domain.signal)));if(t.length===0)return;this.fire(t.map(e=>e.domain.event),!1);for(let e of t)e.fired=!0;this.evalComb()}}fire(e,t){t&&this.evalComb();let n=e.map(e=>this.kernels(e)).filter(e=>e!==void 0),[r]=n;if(n.length===1&&r!==void 0)r.evalApply();else{for(let e of n)e.evalOnly?e.evalOnly():e.evalApply();for(let e of n)e.apply?.()}}bytes(){return new Uint8Array(this.memory.buffer)}byte(e){return this.bytes()[e]??0}fourState(e){return e.fourState??this.plans.fourState}level(e){let t=this.byte(e.offset)&1;return this.fourState(e)&&this.byte(e.offset+1)&1?ny|t:t}setLevel(e,t){let n=this.bytes();if(n[e.offset]=this.byte(e.offset)&-2|t&1,this.fourState(e)){let r=(t&ny)===0?0:1;n[e.offset+1]=this.byte(e.offset+1)&-2|r}}saveLevel(e){return[this.byte(e.offset),this.fourState(e)?this.byte(e.offset+1):0]}restoreLevel(e,t){let n=this.bytes();n[e.offset]=t[0],this.fourState(e)&&(n[e.offset+1]=t[1])}name(e){let t=this.eventNames.get(e);if(t===void 0)throw RangeError(`Unknown event ID ${e}`);return t}plan(e){return this.plans.events[this.name(e)]}};t(((e,t)=>{t.exports={}}))();function ay(e){let t=JSON.parse(e),n={},r={};for(let[e,i]of Object.entries(t)){let t={offset:i.offset,width:i.width,byteSize:i.byte_size>0?i.byte_size:Math.ceil(i.width/8),is4state:i.is_4state,direction:i.direction,arrayElementStride:i.array_element_stride,arrayPlaneSize:i.array_plane_size},a={...t,typeKind:i.type_kind};i.array_dims&&i.array_dims.length>0&&(a.arrayDims=i.array_dims),i.associated_clock&&(a.associatedClock=i.associated_clock),n[e]=a,r[e]=i.type_kind===`string`?a:t}return{signals:n,forDut:r}}function oy(e,t){let n=Object.create(null);for(let[t,r]of Object.entries(e)){let e=r.typeKind,i;i=e===`clock`?`clock`:e.startsWith(`reset`)?`reset`:e===`bit`||e===`string`?e:`logic`;let a={direction:r.direction,type:i,width:r.width,is4state:r.is4state};r.arrayDims&&r.arrayDims.length>0&&(a.arrayDims=r.arrayDims),n[t]=a}let r=Object.create(null),i=new Map;for(let[e,t]of Object.entries(n)){let n=e.indexOf(`.`);if(n<0){r[e]=t;continue}let a=e.slice(0,n),o=e.slice(n+1);if(!i.has(a)){let e=Object.create(null);i.set(a,e),r[a]={direction:`inout`,type:`logic`,width:0,interface:e}}i.get(a)[o]=t}return r}function sy(e,t,n){if(n!==4n&&n!==5n&&n!==260n&&n!==261n)throw Error(`Unsupported WebAssembly floating-point helper: ${n}`);let r=(n&256n)!=0n,i=new DataView(new ArrayBuffer(8)),a=e=>(i.setBigUint64(0,BigInt.asUintN(64,e),!0),r?i.getFloat64(0,!0):i.getFloat32(0,!0)),o=a(e),s=a(t),c=(n&255n)==4n?o%s:o===1||Math.abs(o)===1&&!Number.isFinite(s)&&!Number.isNaN(s)?1:o**s;return r?(i.setFloat64(0,c,!0),i.getBigInt64(0,!0)):(i.setFloat32(0,c,!0),BigInt(i.getUint32(0,!0)))}function cy(e){return()=>e.exports.run()}function ly(){throw Error(`memory files ($readmemh, $readmemb) are not supported in the Playground`)}var uy=class{heap;layout;events;eventNames;knownEventIds;view;runner;fourState;dirty=!1;comb;constructor(e,t){this.heap=t,this.layout=e.layout,this.events=e.events,this.eventNames=Object.keys(e.events),this.knownEventIds=new Set(Object.values(e.events)),this.fourState=e.fourState;let n=Math.max(1,Math.ceil(e.totalSize/65536)),r=new WebAssembly.Memory({initial:n});cv(r,e.fourStateInitRegions),this.view=new DataView(r.buffer);let i=e=>cy(new WebAssembly.Instance(e,{env:{memory:r,celox_extern_4294967295:sy,celox_extern_4294967294:t?.heapCall.bind(t)??ly}}));this.comb=i(e.combModule);let a=new Map;for(let[t,n]of Object.entries(e.eventModules))a.set(t,i(n));let o=ty(e=>a.get(e),(t,n)=>{let r=e.phaseModules[t];return r?i(r[n]):void 0});this.runner=new iy(r,e.edgePlans,e.events,o,this.comb)}evalComb(){this.comb(),this.dirty=!1}flushDirty(){this.dirty&&this.evalComb()}tickOne(e){this.runner.tick(e),this.dirty=!1}edges(e,t){this.dirty=!this.runner.edges(e,t,this.dirty)}activeIsRising(e){return this.runner.activeEdgeIsRising(e)}resolveEvent(e){let t=this.events[e];if(t===void 0)throw Error(`Unknown event '${e}'. Available: ${this.eventNames.join(`, `)}`);return t}signal(e){let t=this.layout[e];if(!t)throw Error(`Unknown port '${e}'. Available: ${Object.keys(this.layout).join(`, `)}`);return t}read(e,t=0){let n=0n,r=e.offset+t*e.byte_size;for(let t=e.byte_size-1;t>=0;t--)n=n<<8n|BigInt(this.view.getUint8(r+t));return e.width<64&&(n&=(1n<<BigInt(e.width))-1n),n}write(e,t){let n=this.layout[e];if(!n)throw Error(`Signal '${e}' not found`);lv(this.view,n,t,this.fourState),this.dirty=!0}dut(){let{signals:e,forDut:t}=ay(JSON.stringify(this.layout)),n=Object.fromEntries(Object.entries(e).filter(([,e])=>e.typeKind===`string`||e.arrayDims?.length)),r=this.heap,i=gv(this.view.buffer,t,oy(n,this.events),{evalComb:()=>this.evalComb(),encodeString:r?.encodeString.bind(r),decodeString:r?.decodeString.bind(r)},this);return new Proxy(i,{get:(e,t)=>{if(Object.hasOwn(e,t))return e[t];let n=this.layout[t];if(n)return n.direction!==`input`&&this.flushDirty(),this.read(n)},set:(e,t,n)=>Object.hasOwn(e,t)?Reflect.set(e,t,n):(this.write(t,n),!0)})}disposed=!1;dispose(){this.disposed=!0,this.heap?.dispose()}fourStateOf(e){let t=this.signal(e);return t.direction!==`input`&&this.flushDirty(),{__fourState:!0,value:this.read(t),mask:t.is_4state?this.read(t,1):0n}}dump(e,t){this.flushDirty();let n=Object.entries(this.layout);t?.(e,n.map(([e,t])=>({name:e,width:t.width})),n.map(([,e])=>this.read(e)))}};function dy(e,t,n){let r=new uy(e,n),i=r.eventNames.length>0?r.events[r.eventNames[0]]:-1,a={defaultEventId:i,knownEventIds:r.knownEventIds,flushDirty:()=>r.flushDirty(),tickOne:e=>r.tickOne(e)},o=e=>{if(e===void 0){if(r.knownEventIds.size===0)throw Error(`Simulator has no events`);return i}let t=typeof e==`number`?e:e.id;if(!r.knownEventIds.has(t))throw RangeError(`Unknown event ID ${t}`);return t},s={dut:r.dut(),warnings:[],tick(e,t){sv(a,e,t)},edges(e){let t=[],n=[];for(let[r,i]of e){if(i!==`posedge`&&i!==`negedge`)throw RangeError(`Unknown clock edge '${String(i)}'`);t.push(o(r)),n.push(i===`posedge`)}r.edges(t,n)},posedge(e){s.edges([[o(e),`posedge`]])},negedge(e){s.edges([[o(e),`negedge`]])},activeEdge(e){let t=o(e);s.edges([[t,r.activeIsRising(t)?`posedge`:`negedge`]])},inactiveEdge(e){let t=o(e);s.edges([[t,r.activeIsRising(t)?`negedge`:`posedge`]])},event(e){return{name:e,id:r.resolveEvent(e)}},fourState(e){return r.fourStateOf(e)},dump(e){r.dump(e,t)},dispose:()=>r.dispose()};return s}function fy(e,t,n){let r=new uy(e,n),{layout:i}=r,a=[],o=new Map,s=0;function c(e){let t=0,n=a.length;for(;t<n;){let r=t+n>>>1;a[r].time<=e.time?t=r+1:n=r}a.splice(t,0,e)}function l(){let e=a[0];if(!e)return null;let t=e.time,n=[];for(;a.length>0&&a[0].time===t;)n.push(a.shift());s=t,r.edges(n.map(e=>e.eventId),n.map(e=>e.nextVal!==0)),r.flushDirty();for(let e of n)e.clockHalfPeriod!=null&&c({time:s+e.clockHalfPeriod,eventId:e.eventId,nextVal:1-e.nextVal,clockHalfPeriod:e.clockHalfPeriod});return s}let u=r.dut(),d={dut:u,warnings:[],addClock(e,t){let n=r.resolveEvent(e);o.set(e,{period:t.period,eventId:n}),c({time:s+(t.initialDelay??0),eventId:n,nextVal:1,clockHalfPeriod:t.period/2})},schedule(e,t){c({time:t.time,eventId:r.resolveEvent(e),nextVal:t.value})},step:l,time(){return s},nextEventTime(){return a[0]?.time??null},runUntil(e,t){let n=t?.maxSteps,r=0;for(;a.length>0&&a[0].time<=e;)if(l(),r++,n!=null&&r>=n)throw Error(`runUntil: exceeded ${n} steps at time ${s} (target ${e})`);s=e},waitUntil(e,t){let n=t?.maxSteps??1e5,r=0;for(;!e()&&a.length!==0;)if(l(),++r>=n)throw Error(`waitUntil: condition not met after ${n} steps at time ${s}`);return s},waitForCycles(e,t,n){if(!o.has(e))throw Error(`No clock registered for '${e}'. Call addClock() first.`);let a=i[e];if(!a)throw Error(`No layout entry for clock '${e}'.`);let s=()=>r.view.getUint8(a.offset)&1,c=s(),l=t;return d.waitUntil(()=>{let e=s();return c===0&&e!==0&&l--,c=e,l<=0},n)},reset(e,t){let n=r.signal(e).type_kind??``;if(!n.startsWith(`reset`))throw Error(`Port '${e}' is not a reset signal (type_kind: '${n}').`);let i=n===`reset_async_low`||n===`reset_sync_low`,a=i?0n:1n,c=i?1n:0n;if(t?.duration!=null)u[e]=a,d.runUntil(s+t.duration);else{let n=o.keys().next().value;if(n)u[e]=a,d.waitForCycles(n,t?.activeCycles??2);else{let t=r.events[e];t===void 0?u[e]=a:(u[e]=c,r.edges([t],[a===1n]),r.flushDirty())}}u[e]=c},event(e){return{name:e,id:r.resolveEvent(e)}},fourState(e){return r.fourStateOf(e)},dump(e){r.dump(e,t)},dispose:()=>r.dispose()};return d}var py=`#share=`,my=131072,hy=524288,gy=64;function _y(e){return!e||e.length>256||e.startsWith(`/`)||e.startsWith(`\\`)||e.includes(`\0`)||e.includes(`\\`)?!1:e.split(`/`).every(e=>e.length>0&&e!==`.`&&e!==`..`)}function vy(e){let t=``,n=32768;for(let r=0;r<e.length;r+=n){let i=e.subarray(r,r+n);t+=String.fromCharCode(...i)}return btoa(t).replace(/\+/g,`-`).replace(/\//g,`_`).replace(/=+$/,``)}function yy(e){if(!/^[A-Za-z0-9_-]*$/.test(e))return null;let t=e.replace(/-/g,`+`).replace(/_/g,`/`)+`=`.repeat((4-e.length%4)%4);try{let e=atob(t),n=new Uint8Array(e.length);for(let t=0;t<e.length;t++)n[t]=e.charCodeAt(t);return n}catch{return null}}async function by(e){if(typeof CompressionStream!=`function`)return null;try{let t=new CompressionStream(`deflate-raw`),n=t.writable.getWriter(),r=n.write(new Uint8Array(e.buffer,e.byteOffset,e.byteLength)).then(()=>n.close()),i=t.readable.getReader(),a=[],o=0;for(;;){let{done:e,value:t}=await i.read();if(e)break;a.push(t),o+=t.byteLength}await r;let s=new Uint8Array(o),c=0;for(let e of a)s.set(e,c),c+=e.byteLength;return s}catch{return null}}async function xy(e,t){if(typeof DecompressionStream!=`function`)return null;try{let n=new DecompressionStream(`deflate-raw`),r=n.writable.getWriter(),i=r.write(new Uint8Array(e.buffer,e.byteOffset,e.byteLength)).then(()=>r.close()).catch(()=>{}),a=n.readable.getReader(),o=[],s=0;for(;;){let{done:e,value:n}=await a.read();if(e)break;if((s+=n.byteLength)>t)return await a.cancel(),null;o.push(n)}await i;let c=new Uint8Array(s),l=0;for(let e of o)c.set(e,l),l+=e.byteLength;return c}catch{return null}}function Sy(e){if(!e||typeof e!=`object`||Array.isArray(e))return null;let t=e;if(t.v!==1||!t.files||typeof t.files!=`object`||Array.isArray(t.files))return null;let n=Object.entries(t.files);if(n.length===0||n.length>gy)return null;let r={};for(let[e,t]of n){if(!_y(e)||typeof t!=`string`)return null;r[e]=t}let i={v:1,files:r};return typeof t.active==`string`&&Object.hasOwn(r,t.active)&&(i.active=t.active),typeof t.target==`string`&&(i.target=t.target),typeof t.args==`string`&&(i.args=t.args),i}async function Cy(e){let t=Sy(e);if(!t)throw Error(`Invalid playground state for sharing`);let n=new TextEncoder().encode(JSON.stringify(t));if(n.byteLength>hy)throw Error(`Playground workspace is too large to encode in a URL`);let r=await by(n),i=r!==null&&r.byteLength<n.byteLength,a=`${py}${i?`z.`:`u.`}${vy(i?r:n)}`;if(a.length>my)throw Error(`Encoded playground URL exceeds maximum length`);return a}async function wy(e){let t=e.startsWith(`#`)?e:`#${e}`;if(!t.startsWith(`#share=`)||t.length>my)return null;let n=t.slice(7),r=n.slice(0,2);if(r!==`z.`&&r!==`u.`)return null;let i=yy(n.slice(2)),a;if(!i)return null;if(r===`z.`)a=await xy(i,hy);else{if(i.byteLength>hy)return null;a=i}if(!a)return null;try{let e=new TextDecoder(`utf-8`,{fatal:!0}).decode(a);return Sy(JSON.parse(e))}catch{return null}}var Ty=`module Counter (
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
`,Ey={sv_adder:{sourcePath:`src/Adder.sv`,source:`module Adder (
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
`},sv_counter:{sourcePath:`src/Counter.sv`,source:Ty,testbench:`import { describe, it, expect } from "vitest";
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
`},sv_counter_vcd:{sourcePath:`src/Counter.sv`,source:Ty,testbench:`import { describe, it, expect } from "vitest";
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
`}},P;{let e=P||={};e[e.NONE=0]=`NONE`,e[e._abstract=1]=`_abstract`,e[e._accessor=2]=`_accessor`,e[e._as=3]=`_as`,e[e._assert=4]=`_assert`,e[e._asserts=5]=`_asserts`,e[e._async=6]=`_async`,e[e._await=7]=`_await`,e[e._checks=8]=`_checks`,e[e._constructor=9]=`_constructor`,e[e._declare=10]=`_declare`,e[e._enum=11]=`_enum`,e[e._exports=12]=`_exports`,e[e._from=13]=`_from`,e[e._get=14]=`_get`,e[e._global=15]=`_global`,e[e._implements=16]=`_implements`,e[e._infer=17]=`_infer`,e[e._interface=18]=`_interface`,e[e._is=19]=`_is`,e[e._keyof=20]=`_keyof`,e[e._mixins=21]=`_mixins`,e[e._module=22]=`_module`,e[e._namespace=23]=`_namespace`,e[e._of=24]=`_of`,e[e._opaque=25]=`_opaque`,e[e._out=26]=`_out`,e[e._override=27]=`_override`,e[e._private=28]=`_private`,e[e._protected=29]=`_protected`,e[e._proto=30]=`_proto`,e[e._public=31]=`_public`,e[e._readonly=32]=`_readonly`,e[e._require=33]=`_require`,e[e._satisfies=34]=`_satisfies`,e[e._set=35]=`_set`,e[e._static=36]=`_static`,e[e._symbol=37]=`_symbol`,e[e._type=38]=`_type`,e[e._unique=39]=`_unique`,e[e._using=40]=`_using`}var F;{let e=F||={};e[e.PRECEDENCE_MASK=15]=`PRECEDENCE_MASK`,e[e.IS_KEYWORD=16]=`IS_KEYWORD`,e[e.IS_ASSIGN=32]=`IS_ASSIGN`,e[e.IS_RIGHT_ASSOCIATIVE=64]=`IS_RIGHT_ASSOCIATIVE`,e[e.IS_PREFIX=128]=`IS_PREFIX`,e[e.IS_POSTFIX=256]=`IS_POSTFIX`,e[e.IS_EXPRESSION_START=512]=`IS_EXPRESSION_START`,e[e.num=512]=`num`,e[e.bigint=1536]=`bigint`,e[e.decimal=2560]=`decimal`,e[e.regexp=3584]=`regexp`,e[e.string=4608]=`string`,e[e.name=5632]=`name`,e[e.eof=6144]=`eof`,e[e.bracketL=7680]=`bracketL`,e[e.bracketR=8192]=`bracketR`,e[e.braceL=9728]=`braceL`,e[e.braceBarL=10752]=`braceBarL`,e[e.braceR=11264]=`braceR`,e[e.braceBarR=12288]=`braceBarR`,e[e.parenL=13824]=`parenL`,e[e.parenR=14336]=`parenR`,e[e.comma=15360]=`comma`,e[e.semi=16384]=`semi`,e[e.colon=17408]=`colon`,e[e.doubleColon=18432]=`doubleColon`,e[e.dot=19456]=`dot`,e[e.question=20480]=`question`,e[e.questionDot=21504]=`questionDot`,e[e.arrow=22528]=`arrow`,e[e.template=23552]=`template`,e[e.ellipsis=24576]=`ellipsis`,e[e.backQuote=25600]=`backQuote`,e[e.dollarBraceL=27136]=`dollarBraceL`,e[e.at=27648]=`at`,e[e.hash=29184]=`hash`,e[e.eq=29728]=`eq`,e[e.assign=30752]=`assign`,e[e.preIncDec=32640]=`preIncDec`,e[e.postIncDec=33664]=`postIncDec`,e[e.bang=34432]=`bang`,e[e.tilde=35456]=`tilde`,e[e.pipeline=35841]=`pipeline`,e[e.nullishCoalescing=36866]=`nullishCoalescing`,e[e.logicalOR=37890]=`logicalOR`,e[e.logicalAND=38915]=`logicalAND`,e[e.bitwiseOR=39940]=`bitwiseOR`,e[e.bitwiseXOR=40965]=`bitwiseXOR`,e[e.bitwiseAND=41990]=`bitwiseAND`,e[e.equality=43015]=`equality`,e[e.lessThan=44040]=`lessThan`,e[e.greaterThan=45064]=`greaterThan`,e[e.relationalOrEqual=46088]=`relationalOrEqual`,e[e.bitShiftL=47113]=`bitShiftL`,e[e.bitShiftR=48137]=`bitShiftR`,e[e.plus=49802]=`plus`,e[e.minus=50826]=`minus`,e[e.modulo=51723]=`modulo`,e[e.star=52235]=`star`,e[e.slash=53259]=`slash`,e[e.exponent=54348]=`exponent`,e[e.jsxName=55296]=`jsxName`,e[e.jsxText=56320]=`jsxText`,e[e.jsxEmptyText=57344]=`jsxEmptyText`,e[e.jsxTagStart=58880]=`jsxTagStart`,e[e.jsxTagEnd=59392]=`jsxTagEnd`,e[e.typeParameterStart=60928]=`typeParameterStart`,e[e.nonNullAssertion=61440]=`nonNullAssertion`,e[e._break=62480]=`_break`,e[e._case=63504]=`_case`,e[e._catch=64528]=`_catch`,e[e._continue=65552]=`_continue`,e[e._debugger=66576]=`_debugger`,e[e._default=67600]=`_default`,e[e._do=68624]=`_do`,e[e._else=69648]=`_else`,e[e._finally=70672]=`_finally`,e[e._for=71696]=`_for`,e[e._function=73232]=`_function`,e[e._if=73744]=`_if`,e[e._return=74768]=`_return`,e[e._switch=75792]=`_switch`,e[e._throw=77456]=`_throw`,e[e._try=77840]=`_try`,e[e._var=78864]=`_var`,e[e._let=79888]=`_let`,e[e._const=80912]=`_const`,e[e._while=81936]=`_while`,e[e._with=82960]=`_with`,e[e._new=84496]=`_new`,e[e._this=85520]=`_this`,e[e._super=86544]=`_super`,e[e._class=87568]=`_class`,e[e._extends=88080]=`_extends`,e[e._export=89104]=`_export`,e[e._import=90640]=`_import`,e[e._yield=91664]=`_yield`,e[e._null=92688]=`_null`,e[e._true=93712]=`_true`,e[e._false=94736]=`_false`,e[e._in=95256]=`_in`,e[e._instanceof=96280]=`_instanceof`,e[e._typeof=97936]=`_typeof`,e[e._void=98960]=`_void`,e[e._delete=99984]=`_delete`,e[e._async=100880]=`_async`,e[e._get=101904]=`_get`,e[e._set=102928]=`_set`,e[e._declare=103952]=`_declare`,e[e._readonly=104976]=`_readonly`,e[e._abstract=106e3]=`_abstract`,e[e._static=107024]=`_static`,e[e._public=107536]=`_public`,e[e._private=108560]=`_private`,e[e._protected=109584]=`_protected`,e[e._override=110608]=`_override`,e[e._as=112144]=`_as`,e[e._enum=113168]=`_enum`,e[e._type=114192]=`_type`,e[e._implements=115216]=`_implements`}function e2(e){switch(e){case F.num:return`num`;case F.bigint:return`bigint`;case F.decimal:return`decimal`;case F.regexp:return`regexp`;case F.string:return`string`;case F.name:return`name`;case F.eof:return`eof`;case F.bracketL:return`[`;case F.bracketR:return`]`;case F.braceL:return`{`;case F.braceBarL:return`{|`;case F.braceR:return`}`;case F.braceBarR:return`|}`;case F.parenL:return`(`;case F.parenR:return`)`;case F.comma:return`,`;case F.semi:return`;`;case F.colon:return`:`;case F.doubleColon:return`::`;case F.dot:return`.`;case F.question:return`?`;case F.questionDot:return`?.`;case F.arrow:return`=>`;case F.template:return`template`;case F.ellipsis:return`...`;case F.backQuote:return"`";case F.dollarBraceL:return"${";case F.at:return`@`;case F.hash:return`#`;case F.eq:return`=`;case F.assign:return`_=`;case F.preIncDec:case F.postIncDec:return`++/--`;case F.bang:return`!`;case F.tilde:return`~`;case F.pipeline:return`|>`;case F.nullishCoalescing:return`??`;case F.logicalOR:return`||`;case F.logicalAND:return`&&`;case F.bitwiseOR:return`|`;case F.bitwiseXOR:return`^`;case F.bitwiseAND:return`&`;case F.equality:return`==/!=`;case F.lessThan:return`<`;case F.greaterThan:return`>`;case F.relationalOrEqual:return`<=/>=`;case F.bitShiftL:return`<<`;case F.bitShiftR:return`>>/>>>`;case F.plus:return`+`;case F.minus:return`-`;case F.modulo:return`%`;case F.star:return`*`;case F.slash:return`/`;case F.exponent:return`**`;case F.jsxName:return`jsxName`;case F.jsxText:return`jsxText`;case F.jsxEmptyText:return`jsxEmptyText`;case F.jsxTagStart:return`jsxTagStart`;case F.jsxTagEnd:return`jsxTagEnd`;case F.typeParameterStart:return`typeParameterStart`;case F.nonNullAssertion:return`nonNullAssertion`;case F._break:return`break`;case F._case:return`case`;case F._catch:return`catch`;case F._continue:return`continue`;case F._debugger:return`debugger`;case F._default:return`default`;case F._do:return`do`;case F._else:return`else`;case F._finally:return`finally`;case F._for:return`for`;case F._function:return`function`;case F._if:return`if`;case F._return:return`return`;case F._switch:return`switch`;case F._throw:return`throw`;case F._try:return`try`;case F._var:return`var`;case F._let:return`let`;case F._const:return`const`;case F._while:return`while`;case F._with:return`with`;case F._new:return`new`;case F._this:return`this`;case F._super:return`super`;case F._class:return`class`;case F._extends:return`extends`;case F._export:return`export`;case F._import:return`import`;case F._yield:return`yield`;case F._null:return`null`;case F._true:return`true`;case F._false:return`false`;case F._in:return`in`;case F._instanceof:return`instanceof`;case F._typeof:return`typeof`;case F._void:return`void`;case F._delete:return`delete`;case F._async:return`async`;case F._get:return`get`;case F._set:return`set`;case F._declare:return`declare`;case F._readonly:return`readonly`;case F._abstract:return`abstract`;case F._static:return`static`;case F._public:return`public`;case F._private:return`private`;case F._protected:return`protected`;case F._override:return`override`;case F._as:return`as`;case F._enum:return`enum`;case F._type:return`type`;case F._implements:return`implements`;default:return``}}var t2=class{constructor(e,t,n){this.startTokenIndex=e,this.endTokenIndex=t,this.isFunctionScope=n}},n2=class{constructor(e,t,n,r,i,a,o,s,c,l,u,d,f){this.potentialArrowAt=e,this.noAnonFunctionType=t,this.inDisallowConditionalTypesContext=n,this.tokensLength=r,this.scopesLength=i,this.pos=a,this.type=o,this.contextualKeyword=s,this.start=c,this.end=l,this.isType=u,this.scopeDepth=d,this.error=f}},r2=class e{constructor(){e.prototype.__init.call(this),e.prototype.__init2.call(this),e.prototype.__init3.call(this),e.prototype.__init4.call(this),e.prototype.__init5.call(this),e.prototype.__init6.call(this),e.prototype.__init7.call(this),e.prototype.__init8.call(this),e.prototype.__init9.call(this),e.prototype.__init10.call(this),e.prototype.__init11.call(this),e.prototype.__init12.call(this),e.prototype.__init13.call(this)}__init(){this.potentialArrowAt=-1}__init2(){this.noAnonFunctionType=!1}__init3(){this.inDisallowConditionalTypesContext=!1}__init4(){this.tokens=[]}__init5(){this.scopes=[]}__init6(){this.pos=0}__init7(){this.type=F.eof}__init8(){this.contextualKeyword=P.NONE}__init9(){this.start=0}__init10(){this.end=0}__init11(){this.isType=!1}__init12(){this.scopeDepth=0}__init13(){this.error=null}snapshot(){return new n2(this.potentialArrowAt,this.noAnonFunctionType,this.inDisallowConditionalTypesContext,this.tokens.length,this.scopes.length,this.pos,this.type,this.contextualKeyword,this.start,this.end,this.isType,this.scopeDepth,this.error)}restoreFromSnapshot(e){this.potentialArrowAt=e.potentialArrowAt,this.noAnonFunctionType=e.noAnonFunctionType,this.inDisallowConditionalTypesContext=e.inDisallowConditionalTypesContext,this.tokens.length=e.tokensLength,this.scopes.length=e.scopesLength,this.pos=e.pos,this.type=e.type,this.contextualKeyword=e.contextualKeyword,this.start=e.start,this.end=e.end,this.isType=e.isType,this.scopeDepth=e.scopeDepth,this.error=e.error}},I;{let e=I||={};e[e.backSpace=8]=`backSpace`,e[e.lineFeed=10]=`lineFeed`,e[e.tab=9]=`tab`,e[e.carriageReturn=13]=`carriageReturn`,e[e.shiftOut=14]=`shiftOut`,e[e.space=32]=`space`,e[e.exclamationMark=33]=`exclamationMark`,e[e.quotationMark=34]=`quotationMark`,e[e.numberSign=35]=`numberSign`,e[e.dollarSign=36]=`dollarSign`,e[e.percentSign=37]=`percentSign`,e[e.ampersand=38]=`ampersand`,e[e.apostrophe=39]=`apostrophe`,e[e.leftParenthesis=40]=`leftParenthesis`,e[e.rightParenthesis=41]=`rightParenthesis`,e[e.asterisk=42]=`asterisk`,e[e.plusSign=43]=`plusSign`,e[e.comma=44]=`comma`,e[e.dash=45]=`dash`,e[e.dot=46]=`dot`,e[e.slash=47]=`slash`,e[e.digit0=48]=`digit0`,e[e.digit1=49]=`digit1`,e[e.digit2=50]=`digit2`,e[e.digit3=51]=`digit3`,e[e.digit4=52]=`digit4`,e[e.digit5=53]=`digit5`,e[e.digit6=54]=`digit6`,e[e.digit7=55]=`digit7`,e[e.digit8=56]=`digit8`,e[e.digit9=57]=`digit9`,e[e.colon=58]=`colon`,e[e.semicolon=59]=`semicolon`,e[e.lessThan=60]=`lessThan`,e[e.equalsTo=61]=`equalsTo`,e[e.greaterThan=62]=`greaterThan`,e[e.questionMark=63]=`questionMark`,e[e.atSign=64]=`atSign`,e[e.uppercaseA=65]=`uppercaseA`,e[e.uppercaseB=66]=`uppercaseB`,e[e.uppercaseC=67]=`uppercaseC`,e[e.uppercaseD=68]=`uppercaseD`,e[e.uppercaseE=69]=`uppercaseE`,e[e.uppercaseF=70]=`uppercaseF`,e[e.uppercaseG=71]=`uppercaseG`,e[e.uppercaseH=72]=`uppercaseH`,e[e.uppercaseI=73]=`uppercaseI`,e[e.uppercaseJ=74]=`uppercaseJ`,e[e.uppercaseK=75]=`uppercaseK`,e[e.uppercaseL=76]=`uppercaseL`,e[e.uppercaseM=77]=`uppercaseM`,e[e.uppercaseN=78]=`uppercaseN`,e[e.uppercaseO=79]=`uppercaseO`,e[e.uppercaseP=80]=`uppercaseP`,e[e.uppercaseQ=81]=`uppercaseQ`,e[e.uppercaseR=82]=`uppercaseR`,e[e.uppercaseS=83]=`uppercaseS`,e[e.uppercaseT=84]=`uppercaseT`,e[e.uppercaseU=85]=`uppercaseU`,e[e.uppercaseV=86]=`uppercaseV`,e[e.uppercaseW=87]=`uppercaseW`,e[e.uppercaseX=88]=`uppercaseX`,e[e.uppercaseY=89]=`uppercaseY`,e[e.uppercaseZ=90]=`uppercaseZ`,e[e.leftSquareBracket=91]=`leftSquareBracket`,e[e.backslash=92]=`backslash`,e[e.rightSquareBracket=93]=`rightSquareBracket`,e[e.caret=94]=`caret`,e[e.underscore=95]=`underscore`,e[e.graveAccent=96]=`graveAccent`,e[e.lowercaseA=97]=`lowercaseA`,e[e.lowercaseB=98]=`lowercaseB`,e[e.lowercaseC=99]=`lowercaseC`,e[e.lowercaseD=100]=`lowercaseD`,e[e.lowercaseE=101]=`lowercaseE`,e[e.lowercaseF=102]=`lowercaseF`,e[e.lowercaseG=103]=`lowercaseG`,e[e.lowercaseH=104]=`lowercaseH`,e[e.lowercaseI=105]=`lowercaseI`,e[e.lowercaseJ=106]=`lowercaseJ`,e[e.lowercaseK=107]=`lowercaseK`,e[e.lowercaseL=108]=`lowercaseL`,e[e.lowercaseM=109]=`lowercaseM`,e[e.lowercaseN=110]=`lowercaseN`,e[e.lowercaseO=111]=`lowercaseO`,e[e.lowercaseP=112]=`lowercaseP`,e[e.lowercaseQ=113]=`lowercaseQ`,e[e.lowercaseR=114]=`lowercaseR`,e[e.lowercaseS=115]=`lowercaseS`,e[e.lowercaseT=116]=`lowercaseT`,e[e.lowercaseU=117]=`lowercaseU`,e[e.lowercaseV=118]=`lowercaseV`,e[e.lowercaseW=119]=`lowercaseW`,e[e.lowercaseX=120]=`lowercaseX`,e[e.lowercaseY=121]=`lowercaseY`,e[e.lowercaseZ=122]=`lowercaseZ`,e[e.leftCurlyBrace=123]=`leftCurlyBrace`,e[e.verticalBar=124]=`verticalBar`,e[e.rightCurlyBrace=125]=`rightCurlyBrace`,e[e.tilde=126]=`tilde`,e[e.nonBreakingSpace=160]=`nonBreakingSpace`,e[e.oghamSpaceMark=5760]=`oghamSpaceMark`,e[e.lineSeparator=8232]=`lineSeparator`,e[e.paragraphSeparator=8233]=`paragraphSeparator`}var i2,L,R,z,B,a2;function o2(){return a2++}function s2(e){if(`pos`in e){let t=l2(e.pos);e.message+=` (${t.line}:${t.column})`,e.loc=t}return e}var c2=class{constructor(e,t){this.line=e,this.column=t}};function l2(e){let t=1,n=1;for(let r=0;r<e;r++)B.charCodeAt(r)===I.lineFeed?(t++,n=1):n++;return new c2(t,n)}function u2(e,t,n,r){B=e,z=new r2,a2=1,i2=t,L=n,R=r}function V(e){return z.contextualKeyword===e}function d2(e){let t=p4();return t.type===F.name&&t.contextualKeyword===e}function f2(e){return z.contextualKeyword===e&&J(F.name)}function p2(e){f2(e)||U()}function m2(){return Y(F.eof)||Y(F.braceR)||h2()}function h2(){let e=z.tokens[z.tokens.length-1],t=e?e.end:0;for(let e=t;e<z.start;e++){let t=B.charCodeAt(e);if(t===I.lineFeed||t===I.carriageReturn||t===8232||t===8233)return!0}return!1}function g2(){let e=m4();for(let t=z.end;t<e;t++){let e=B.charCodeAt(t);if(e===I.lineFeed||e===I.carriageReturn||e===8232||e===8233)return!0}return!1}function _2(){return J(F.semi)||m2()}function v2(){_2()||U(`Unexpected token, expected ";"`)}function H(e){J(e)||U(`Unexpected token, expected "${e2(e)}"`)}function U(e=`Unexpected token`,t=z.start){if(z.error)return;let n=SyntaxError(e);n.pos=t,z.error=n,z.pos=B.length,X(F.eof)}var y2=[9,11,12,I.space,I.nonBreakingSpace,I.oghamSpaceMark,8192,8193,8194,8195,8196,8197,8198,8199,8200,8201,8202,8239,8287,12288,65279],b2=/(?:\s|\/\/.*|\/\*[^]*?\*\/)*/g,x2=new Uint8Array(65536);for(let e of y2)x2[e]=1;function S2(e){if(e<48)return e===36;if(e<58)return!0;if(e<65)return!1;if(e<91)return!0;if(e<97)return e===95;if(e<123)return!0;if(e<128)return!1;throw Error(`Should not be called with non-ASCII char code.`)}var C2=new Uint8Array(65536);for(let e=0;e<128;e++)C2[e]=+!!S2(e);for(let e=128;e<65536;e++)C2[e]=1;for(let e of y2)C2[e]=0;C2[8232]=0,C2[8233]=0;var w2=C2.slice();for(let e=I.digit0;e<=I.digit9;e++)w2[e]=0;var T2=new Int32Array([-1,27,783,918,1755,2376,2862,3483,-1,3699,-1,4617,4752,4833,5130,5508,5940,-1,6480,6939,7749,8181,8451,8613,-1,8829,-1,-1,-1,54,243,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,432,-1,-1,-1,675,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,81,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,108,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,135,-1,-1,-1,-1,-1,-1,-1,-1,-1,162,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,189,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,216,-1,-1,-1,-1,-1,-1,P._abstract<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,270,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,297,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,324,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,351,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,378,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,405,-1,-1,-1,-1,-1,-1,-1,-1,P._accessor<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._as<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,459,-1,-1,-1,-1,-1,594,-1,-1,-1,-1,-1,-1,486,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,513,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,540,-1,-1,-1,-1,-1,-1,P._assert<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,567,-1,-1,-1,-1,-1,-1,-1,P._asserts<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,621,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,648,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._async<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,702,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,729,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,756,-1,-1,-1,-1,-1,-1,P._await<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,810,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,837,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,864,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,891,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._break<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,945,-1,-1,-1,-1,-1,-1,1107,-1,-1,-1,1242,-1,-1,1350,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,972,1026,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,999,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._case<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1053,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1080,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._catch<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1134,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1161,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1188,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1215,-1,-1,-1,-1,-1,-1,-1,P._checks<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1269,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1296,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1323,-1,-1,-1,-1,-1,-1,-1,(F._class<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1377,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1404,1620,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1431,-1,-1,-1,-1,-1,-1,(F._const<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1458,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1485,-1,-1,-1,-1,-1,-1,-1,-1,1512,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1539,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1566,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1593,-1,-1,-1,-1,-1,-1,-1,-1,P._constructor<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1647,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1674,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1701,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1728,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._continue<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1782,-1,-1,-1,-1,-1,-1,-1,-1,-1,2349,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1809,1971,-1,-1,2106,-1,-1,-1,-1,-1,2241,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1836,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1863,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1890,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1917,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1944,-1,-1,-1,-1,-1,-1,-1,-1,(F._debugger<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1998,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2025,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2052,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2079,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._declare<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2133,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2160,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2187,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2214,-1,-1,-1,-1,-1,-1,(F._default<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2268,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2295,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2322,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._delete<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._do<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2403,-1,2484,-1,-1,-1,-1,-1,-1,-1,-1,-1,2565,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2430,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2457,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._else<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2511,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2538,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._enum<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2592,-1,-1,-1,2727,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2619,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2646,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2673,-1,-1,-1,-1,-1,-1,(F._export<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2700,-1,-1,-1,-1,-1,-1,-1,P._exports<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2754,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2781,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2808,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2835,-1,-1,-1,-1,-1,-1,-1,(F._extends<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2889,-1,-1,-1,-1,-1,-1,-1,2997,-1,-1,-1,-1,-1,3159,-1,-1,3213,-1,-1,3294,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2916,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2943,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2970,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._false<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3024,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3051,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3078,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3105,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3132,-1,(F._finally<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3186,-1,-1,-1,-1,-1,-1,-1,-1,(F._for<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3240,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3267,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._from<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3321,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3348,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3375,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3402,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3429,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3456,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._function<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3510,-1,-1,-1,-1,-1,-1,3564,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3537,-1,-1,-1,-1,-1,-1,P._get<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3591,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3618,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3645,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3672,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._global<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3726,-1,-1,-1,-1,-1,-1,3753,4077,-1,-1,-1,-1,4590,-1,-1,-1,-1,-1,-1,-1,(F._if<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3780,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3807,-1,-1,3996,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3834,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3861,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3888,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3915,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3942,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3969,-1,-1,-1,-1,-1,-1,-1,P._implements<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4023,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4050,-1,-1,-1,-1,-1,-1,(F._import<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._in<<1)+1,-1,-1,-1,-1,-1,4104,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4185,4401,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4131,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4158,-1,-1,-1,-1,-1,-1,-1,-1,P._infer<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4212,-1,-1,-1,-1,-1,-1,-1,4239,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4266,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4293,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4320,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4347,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4374,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._instanceof<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4428,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4455,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4482,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4509,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4536,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4563,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._interface<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._is<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4644,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4671,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4698,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4725,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._keyof<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4779,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4806,-1,-1,-1,-1,-1,-1,(F._let<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4860,-1,-1,-1,-1,-1,4995,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4887,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4914,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4941,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4968,-1,-1,-1,-1,-1,-1,-1,P._mixins<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5022,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5049,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5076,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5103,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._module<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5157,-1,-1,-1,5373,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5427,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5184,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5211,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5238,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5265,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5292,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5319,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5346,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._namespace<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5400,-1,-1,-1,(F._new<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5454,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5481,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._null<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5535,-1,-1,-1,-1,-1,-1,-1,-1,-1,5562,-1,-1,-1,-1,5697,5751,-1,-1,-1,-1,P._of<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5589,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5616,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5643,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5670,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._opaque<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5724,-1,-1,-1,-1,-1,-1,P._out<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5778,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5805,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5832,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5859,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5886,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5913,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._override<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5967,-1,-1,6345,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5994,-1,-1,-1,-1,-1,6129,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6021,-1,-1,-1,-1,-1,6048,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6075,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6102,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._private<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6156,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6183,-1,-1,-1,-1,-1,-1,-1,-1,-1,6318,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6210,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6237,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6264,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6291,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._protected<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._proto<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6372,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6399,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6426,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6453,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._public<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6507,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6534,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6696,-1,-1,6831,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6561,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6588,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6615,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6642,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6669,-1,P._readonly<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6723,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6750,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6777,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6804,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._require<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6858,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6885,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6912,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._return<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6966,-1,-1,-1,7182,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7236,7371,-1,7479,-1,7614,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6993,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7020,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7047,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7074,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7101,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7128,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7155,-1,-1,-1,-1,-1,-1,-1,P._satisfies<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7209,-1,-1,-1,-1,-1,-1,P._set<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7263,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7290,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7317,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7344,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._static<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7398,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7425,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7452,-1,-1,-1,-1,-1,-1,-1,-1,(F._super<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7506,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7533,-1,-1,-1,-1,-1,-1,-1,-1,-1,7560,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7587,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._switch<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7641,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7668,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7695,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7722,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._symbol<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7776,-1,-1,-1,-1,-1,-1,-1,-1,-1,7938,-1,-1,-1,-1,-1,-1,8046,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7803,-1,-1,-1,-1,-1,-1,-1,-1,7857,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7830,-1,-1,-1,-1,-1,-1,-1,(F._this<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7884,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7911,-1,-1,-1,(F._throw<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7965,-1,-1,-1,8019,-1,-1,-1,-1,-1,-1,7992,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._true<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._try<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8073,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8100,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._type<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8127,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8154,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._typeof<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8208,-1,-1,-1,-1,8343,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8235,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8262,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8289,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8316,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._unique<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8370,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8397,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8424,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._using<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8478,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8532,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8505,-1,-1,-1,-1,-1,-1,-1,-1,(F._var<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8559,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8586,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._void<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8640,8748,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8667,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8694,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8721,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._while<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8775,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8802,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._with<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8856,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8883,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8910,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8937,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._yield<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1]);function E2(){let e=0,t=0,n=z.pos;for(;n<B.length&&!((t=B.charCodeAt(n))<I.lowercaseA||t>I.lowercaseZ);){let r=T2[e+(t-I.lowercaseA)+1];if(r===-1)break;e=r,n++}let r=T2[e];if(r>-1&&!C2[t])z.pos=n,r&1?X(r>>>1):X(F.name,r>>>1);else{for(;n<B.length;){let e=B.charCodeAt(n);if(C2[e])n++;else if(e===I.backslash){if(n+=2,B.charCodeAt(n)===I.leftCurlyBrace){for(;n<B.length&&B.charCodeAt(n)!==I.rightCurlyBrace;)n++;n++}}else if(e===I.atSign&&B.charCodeAt(n+1)===I.atSign)n+=2;else break}z.pos=n,X(F.name)}}var W;{let e=W||={};e[e.Access=0]=`Access`,e[e.ExportAccess=1]=`ExportAccess`,e[e.TopLevelDeclaration=2]=`TopLevelDeclaration`,e[e.FunctionScopedDeclaration=3]=`FunctionScopedDeclaration`,e[e.BlockScopedDeclaration=4]=`BlockScopedDeclaration`,e[e.ObjectShorthandTopLevelDeclaration=5]=`ObjectShorthandTopLevelDeclaration`,e[e.ObjectShorthandFunctionScopedDeclaration=6]=`ObjectShorthandFunctionScopedDeclaration`,e[e.ObjectShorthandBlockScopedDeclaration=7]=`ObjectShorthandBlockScopedDeclaration`,e[e.ObjectShorthand=8]=`ObjectShorthand`,e[e.ImportDeclaration=9]=`ImportDeclaration`,e[e.ObjectKey=10]=`ObjectKey`,e[e.ImportAccess=11]=`ImportAccess`}var e4;{let e=e4||={};e[e.NoChildren=0]=`NoChildren`,e[e.OneChild=1]=`OneChild`,e[e.StaticChildren=2]=`StaticChildren`,e[e.KeyAfterPropSpread=3]=`KeyAfterPropSpread`}function t4(e){let t=e.identifierRole;return t===W.TopLevelDeclaration||t===W.FunctionScopedDeclaration||t===W.BlockScopedDeclaration||t===W.ObjectShorthandTopLevelDeclaration||t===W.ObjectShorthandFunctionScopedDeclaration||t===W.ObjectShorthandBlockScopedDeclaration}function n4(e){let t=e.identifierRole;return t===W.FunctionScopedDeclaration||t===W.BlockScopedDeclaration||t===W.ObjectShorthandFunctionScopedDeclaration||t===W.ObjectShorthandBlockScopedDeclaration}function r4(e){let t=e.identifierRole;return t===W.TopLevelDeclaration||t===W.ObjectShorthandTopLevelDeclaration||t===W.ImportDeclaration}function i4(e){let t=e.identifierRole;return t===W.TopLevelDeclaration||t===W.BlockScopedDeclaration||t===W.ObjectShorthandTopLevelDeclaration||t===W.ObjectShorthandBlockScopedDeclaration}function a4(e){let t=e.identifierRole;return t===W.FunctionScopedDeclaration||t===W.ObjectShorthandFunctionScopedDeclaration}function o4(e){return e.identifierRole===W.ObjectShorthandTopLevelDeclaration||e.identifierRole===W.ObjectShorthandBlockScopedDeclaration||e.identifierRole===W.ObjectShorthandFunctionScopedDeclaration}var s4=class{constructor(){this.type=z.type,this.contextualKeyword=z.contextualKeyword,this.start=z.start,this.end=z.end,this.scopeDepth=z.scopeDepth,this.isType=z.isType,this.identifierRole=null,this.jsxRole=null,this.shadowsGlobal=!1,this.isAsyncOperation=!1,this.contextId=null,this.rhsEndIndex=null,this.isExpression=!1,this.numNullishCoalesceStarts=0,this.numNullishCoalesceEnds=0,this.isOptionalChainStart=!1,this.isOptionalChainEnd=!1,this.subscriptStartIndex=null,this.nullishStartIndex=null}};function G(){z.tokens.push(new s4),_4()}function c4(){z.tokens.push(new s4),z.start=z.pos,d3()}function l4(){z.type===F.assign&&--z.pos,o3()}function K(e){for(let t=z.tokens.length-e;t<z.tokens.length;t++)z.tokens[t].isType=!0;let t=z.isType;return z.isType=!0,t}function q(e){z.isType=e}function J(e){return Y(e)?(G(),!0):!1}function u4(e){let t=z.isType;z.isType=!0,J(e),z.isType=t}function Y(e){return z.type===e}function d4(){let e=z.snapshot();G();let t=z.type;return z.restoreFromSnapshot(e),t}var f4=class{constructor(e,t){this.type=e,this.contextualKeyword=t}};function p4(){let e=z.snapshot();G();let t=z.type,n=z.contextualKeyword;return z.restoreFromSnapshot(e),new f4(t,n)}function m4(){return h4(z.pos)}function h4(e){return b2.lastIndex=e,e+b2.exec(B)[0].length}function g4(){return B.charCodeAt(m4())}function _4(){if(b4(),z.start=z.pos,z.pos>=B.length){let e=z.tokens;e.length>=2&&e[e.length-1].start>=B.length&&e[e.length-2].start>=B.length&&U(`Unexpectedly reached the end of input.`),X(F.eof)}else{let e=B.charCodeAt(z.pos);w2[e]||e===I.backslash||e===I.atSign&&B.charCodeAt(z.pos+1)===I.atSign?E2():a3(e)}}function v4(){for(;B.charCodeAt(z.pos)!==I.asterisk||B.charCodeAt(z.pos+1)!==I.slash;)if(z.pos++,z.pos>B.length){U(`Unterminated comment`,z.pos-2);return}z.pos+=2}function y4(e){let t=B.charCodeAt(z.pos+=e);if(z.pos<B.length)for(;t!==I.lineFeed&&t!==I.carriageReturn&&t!==I.lineSeparator&&t!==I.paragraphSeparator&&++z.pos<B.length;)t=B.charCodeAt(z.pos)}function b4(){for(;z.pos<B.length;){let e=B.charCodeAt(z.pos);switch(e){case I.carriageReturn:B.charCodeAt(z.pos+1)===I.lineFeed&&++z.pos;case I.lineFeed:case I.lineSeparator:case I.paragraphSeparator:++z.pos;break;case I.slash:switch(B.charCodeAt(z.pos+1)){case I.asterisk:z.pos+=2,v4();break;case I.slash:y4(2);break;default:return}break;default:if(x2[e])++z.pos;else return}}}function X(e,t=P.NONE){z.end=z.pos,z.type=e,z.contextualKeyword=t}function x4(){let e=B.charCodeAt(z.pos+1);e>=I.digit0&&e<=I.digit9?l3(!0):e===I.dot&&B.charCodeAt(z.pos+2)===I.dot?(z.pos+=3,X(F.ellipsis)):(++z.pos,X(F.dot))}function S4(){B.charCodeAt(z.pos+1)===I.equalsTo?Z(F.assign,2):Z(F.slash,1)}function C4(e){let t=e===I.asterisk?F.star:F.modulo,n=1,r=B.charCodeAt(z.pos+1);e===I.asterisk&&r===I.asterisk&&(n++,r=B.charCodeAt(z.pos+2),t=F.exponent),r===I.equalsTo&&B.charCodeAt(z.pos+2)!==I.greaterThan&&(n++,t=F.assign),Z(t,n)}function w4(e){let t=B.charCodeAt(z.pos+1);if(t===e)B.charCodeAt(z.pos+2)===I.equalsTo?Z(F.assign,3):Z(e===I.verticalBar?F.logicalOR:F.logicalAND,2);else{if(e===I.verticalBar){if(t===I.greaterThan){Z(F.pipeline,2);return}if(t===I.rightCurlyBrace&&R){Z(F.braceBarR,2);return}}t===I.equalsTo?Z(F.assign,2):Z(e===I.verticalBar?F.bitwiseOR:F.bitwiseAND,1)}}function T4(){B.charCodeAt(z.pos+1)===I.equalsTo?Z(F.assign,2):Z(F.bitwiseXOR,1)}function E4(e){let t=B.charCodeAt(z.pos+1);t===e?Z(F.preIncDec,2):t===I.equalsTo?Z(F.assign,2):e===I.plusSign?Z(F.plus,1):Z(F.minus,1)}function e3(){let e=B.charCodeAt(z.pos+1);if(e===I.lessThan){if(B.charCodeAt(z.pos+2)===I.equalsTo){Z(F.assign,3);return}z.isType?Z(F.lessThan,1):Z(F.bitShiftL,2)}else e===I.equalsTo?Z(F.relationalOrEqual,2):Z(F.lessThan,1)}function t3(){if(z.isType){Z(F.greaterThan,1);return}let e=B.charCodeAt(z.pos+1);if(e===I.greaterThan){let e=B.charCodeAt(z.pos+2)===I.greaterThan?3:2;if(B.charCodeAt(z.pos+e)===I.equalsTo){Z(F.assign,e+1);return}Z(F.bitShiftR,e)}else e===I.equalsTo?Z(F.relationalOrEqual,2):Z(F.greaterThan,1)}function n3(){z.type===F.greaterThan&&(--z.pos,t3())}function r3(e){let t=B.charCodeAt(z.pos+1);t===I.equalsTo?Z(F.equality,B.charCodeAt(z.pos+2)===I.equalsTo?3:2):e===I.equalsTo&&t===I.greaterThan?(z.pos+=2,X(F.arrow)):Z(e===I.equalsTo?F.eq:F.bang,1)}function i3(){let e=B.charCodeAt(z.pos+1),t=B.charCodeAt(z.pos+2);e===I.questionMark&&!(R&&z.isType)?t===I.equalsTo?Z(F.assign,3):Z(F.nullishCoalescing,2):e===I.dot&&!(t>=I.digit0&&t<=I.digit9)?(z.pos+=2,X(F.questionDot)):(++z.pos,X(F.question))}function a3(e){switch(e){case I.numberSign:++z.pos,X(F.hash);return;case I.dot:x4();return;case I.leftParenthesis:++z.pos,X(F.parenL);return;case I.rightParenthesis:++z.pos,X(F.parenR);return;case I.semicolon:++z.pos,X(F.semi);return;case I.comma:++z.pos,X(F.comma);return;case I.leftSquareBracket:++z.pos,X(F.bracketL);return;case I.rightSquareBracket:++z.pos,X(F.bracketR);return;case I.leftCurlyBrace:R&&B.charCodeAt(z.pos+1)===I.verticalBar?Z(F.braceBarL,2):(++z.pos,X(F.braceL));return;case I.rightCurlyBrace:++z.pos,X(F.braceR);return;case I.colon:B.charCodeAt(z.pos+1)===I.colon?Z(F.doubleColon,2):(++z.pos,X(F.colon));return;case I.questionMark:i3();return;case I.atSign:++z.pos,X(F.at);return;case I.graveAccent:++z.pos,X(F.backQuote);return;case I.digit0:{let e=B.charCodeAt(z.pos+1);if(e===I.lowercaseX||e===I.uppercaseX||e===I.lowercaseO||e===I.uppercaseO||e===I.lowercaseB||e===I.uppercaseB){c3();return}}case I.digit1:case I.digit2:case I.digit3:case I.digit4:case I.digit5:case I.digit6:case I.digit7:case I.digit8:case I.digit9:l3(!1);return;case I.quotationMark:case I.apostrophe:u3(e);return;case I.slash:S4();return;case I.percentSign:case I.asterisk:C4(e);return;case I.verticalBar:case I.ampersand:w4(e);return;case I.caret:T4();return;case I.plusSign:case I.dash:E4(e);return;case I.lessThan:e3();return;case I.greaterThan:t3();return;case I.equalsTo:case I.exclamationMark:r3(e);return;case I.tilde:Z(F.tilde,1);return}U(`Unexpected character '${String.fromCharCode(e)}'`,z.pos)}function Z(e,t){z.pos+=t,X(e)}function o3(){let e=z.pos,t=!1,n=!1;for(;;){if(z.pos>=B.length){U(`Unterminated regular expression`,e);return}let r=B.charCodeAt(z.pos);if(t)t=!1;else{if(r===I.leftSquareBracket)n=!0;else if(r===I.rightSquareBracket&&n)n=!1;else if(r===I.slash&&!n)break;t=r===I.backslash}++z.pos}++z.pos,f3(),X(F.regexp)}function s3(){for(;;){let e=B.charCodeAt(z.pos);if(e>=I.digit0&&e<=I.digit9||e===I.underscore)z.pos++;else break}}function c3(){for(z.pos+=2;;){let e=B.charCodeAt(z.pos);if(e>=I.digit0&&e<=I.digit9||e>=I.lowercaseA&&e<=I.lowercaseF||e>=I.uppercaseA&&e<=I.uppercaseF||e===I.underscore)z.pos++;else break}B.charCodeAt(z.pos)===I.lowercaseN?(++z.pos,X(F.bigint)):X(F.num)}function l3(e){let t=!1,n=!1;e||s3();let r=B.charCodeAt(z.pos);r===I.dot&&(++z.pos,s3(),r=B.charCodeAt(z.pos)),(r===I.uppercaseE||r===I.lowercaseE)&&(((r=B.charCodeAt(++z.pos))===I.plusSign||r===I.dash)&&++z.pos,s3(),r=B.charCodeAt(z.pos)),r===I.lowercaseN?(++z.pos,t=!0):r===I.lowercaseM&&(++z.pos,n=!0),X(t?F.bigint:n?F.decimal:F.num)}function u3(e){for(z.pos++;;){if(z.pos>=B.length){U(`Unterminated string constant`);return}let t=B.charCodeAt(z.pos);if(t===I.backslash)z.pos++;else if(t===e)break;z.pos++}z.pos++,X(F.string)}function d3(){for(;;){if(z.pos>=B.length){U(`Unterminated template`);return}let e=B.charCodeAt(z.pos);if(e===I.graveAccent||e===I.dollarSign&&B.charCodeAt(z.pos+1)===I.leftCurlyBrace){if(z.pos===z.start&&Y(F.template)){if(e===I.dollarSign){z.pos+=2,X(F.dollarBraceL);return}++z.pos,X(F.backQuote);return}X(F.template);return}e===I.backslash&&z.pos++,z.pos++}}function f3(){for(;z.pos<B.length;){let e=B.charCodeAt(z.pos);if(C2[e])z.pos++;else if(e===I.backslash){if(z.pos+=2,B.charCodeAt(z.pos)===I.leftCurlyBrace){for(;z.pos<B.length&&B.charCodeAt(z.pos)!==I.rightCurlyBrace;)z.pos++;z.pos++}}else break}}function p3(e,t=e.currentIndex()){let n=t+1;if(m3(e,n)){let r=e.identifierNameAtIndex(t);return{isType:!1,leftName:r,rightName:r,endIndex:n}}if(n++,m3(e,n))return{isType:!0,leftName:null,rightName:null,endIndex:n};if(n++,m3(e,n))return{isType:!1,leftName:e.identifierNameAtIndex(t),rightName:e.identifierNameAtIndex(t+2),endIndex:n};if(n++,m3(e,n))return{isType:!0,leftName:null,rightName:null,endIndex:n};throw Error(`Unexpected import/export specifier at ${t}`)}function m3(e,t){let n=e.tokens[t];return n.type===F.braceR||n.type===F.comma}var h3=new Map([[`quot`,`"`],[`amp`,`&`],[`apos`,`'`],[`lt`,`<`],[`gt`,`>`],[`nbsp`,`\xA0`],[`iexcl`,`¡`],[`cent`,`¢`],[`pound`,`£`],[`curren`,`¤`],[`yen`,`¥`],[`brvbar`,`¦`],[`sect`,`§`],[`uml`,`¨`],[`copy`,`©`],[`ordf`,`ª`],[`laquo`,`«`],[`not`,`¬`],[`shy`,`­`],[`reg`,`®`],[`macr`,`¯`],[`deg`,`°`],[`plusmn`,`±`],[`sup2`,`²`],[`sup3`,`³`],[`acute`,`´`],[`micro`,`µ`],[`para`,`¶`],[`middot`,`·`],[`cedil`,`¸`],[`sup1`,`¹`],[`ordm`,`º`],[`raquo`,`»`],[`frac14`,`¼`],[`frac12`,`½`],[`frac34`,`¾`],[`iquest`,`¿`],[`Agrave`,`À`],[`Aacute`,`Á`],[`Acirc`,`Â`],[`Atilde`,`Ã`],[`Auml`,`Ä`],[`Aring`,`Å`],[`AElig`,`Æ`],[`Ccedil`,`Ç`],[`Egrave`,`È`],[`Eacute`,`É`],[`Ecirc`,`Ê`],[`Euml`,`Ë`],[`Igrave`,`Ì`],[`Iacute`,`Í`],[`Icirc`,`Î`],[`Iuml`,`Ï`],[`ETH`,`Ð`],[`Ntilde`,`Ñ`],[`Ograve`,`Ò`],[`Oacute`,`Ó`],[`Ocirc`,`Ô`],[`Otilde`,`Õ`],[`Ouml`,`Ö`],[`times`,`×`],[`Oslash`,`Ø`],[`Ugrave`,`Ù`],[`Uacute`,`Ú`],[`Ucirc`,`Û`],[`Uuml`,`Ü`],[`Yacute`,`Ý`],[`THORN`,`Þ`],[`szlig`,`ß`],[`agrave`,`à`],[`aacute`,`á`],[`acirc`,`â`],[`atilde`,`ã`],[`auml`,`ä`],[`aring`,`å`],[`aelig`,`æ`],[`ccedil`,`ç`],[`egrave`,`è`],[`eacute`,`é`],[`ecirc`,`ê`],[`euml`,`ë`],[`igrave`,`ì`],[`iacute`,`í`],[`icirc`,`î`],[`iuml`,`ï`],[`eth`,`ð`],[`ntilde`,`ñ`],[`ograve`,`ò`],[`oacute`,`ó`],[`ocirc`,`ô`],[`otilde`,`õ`],[`ouml`,`ö`],[`divide`,`÷`],[`oslash`,`ø`],[`ugrave`,`ù`],[`uacute`,`ú`],[`ucirc`,`û`],[`uuml`,`ü`],[`yacute`,`ý`],[`thorn`,`þ`],[`yuml`,`ÿ`],[`OElig`,`Œ`],[`oelig`,`œ`],[`Scaron`,`Š`],[`scaron`,`š`],[`Yuml`,`Ÿ`],[`fnof`,`ƒ`],[`circ`,`ˆ`],[`tilde`,`˜`],[`Alpha`,`Α`],[`Beta`,`Β`],[`Gamma`,`Γ`],[`Delta`,`Δ`],[`Epsilon`,`Ε`],[`Zeta`,`Ζ`],[`Eta`,`Η`],[`Theta`,`Θ`],[`Iota`,`Ι`],[`Kappa`,`Κ`],[`Lambda`,`Λ`],[`Mu`,`Μ`],[`Nu`,`Ν`],[`Xi`,`Ξ`],[`Omicron`,`Ο`],[`Pi`,`Π`],[`Rho`,`Ρ`],[`Sigma`,`Σ`],[`Tau`,`Τ`],[`Upsilon`,`Υ`],[`Phi`,`Φ`],[`Chi`,`Χ`],[`Psi`,`Ψ`],[`Omega`,`Ω`],[`alpha`,`α`],[`beta`,`β`],[`gamma`,`γ`],[`delta`,`δ`],[`epsilon`,`ε`],[`zeta`,`ζ`],[`eta`,`η`],[`theta`,`θ`],[`iota`,`ι`],[`kappa`,`κ`],[`lambda`,`λ`],[`mu`,`μ`],[`nu`,`ν`],[`xi`,`ξ`],[`omicron`,`ο`],[`pi`,`π`],[`rho`,`ρ`],[`sigmaf`,`ς`],[`sigma`,`σ`],[`tau`,`τ`],[`upsilon`,`υ`],[`phi`,`φ`],[`chi`,`χ`],[`psi`,`ψ`],[`omega`,`ω`],[`thetasym`,`ϑ`],[`upsih`,`ϒ`],[`piv`,`ϖ`],[`ensp`,` `],[`emsp`,` `],[`thinsp`,` `],[`zwnj`,`‌`],[`zwj`,`‍`],[`lrm`,`‎`],[`rlm`,`‏`],[`ndash`,`–`],[`mdash`,`—`],[`lsquo`,`‘`],[`rsquo`,`’`],[`sbquo`,`‚`],[`ldquo`,`“`],[`rdquo`,`”`],[`bdquo`,`„`],[`dagger`,`†`],[`Dagger`,`‡`],[`bull`,`•`],[`hellip`,`…`],[`permil`,`‰`],[`prime`,`′`],[`Prime`,`″`],[`lsaquo`,`‹`],[`rsaquo`,`›`],[`oline`,`‾`],[`frasl`,`⁄`],[`euro`,`€`],[`image`,`ℑ`],[`weierp`,`℘`],[`real`,`ℜ`],[`trade`,`™`],[`alefsym`,`ℵ`],[`larr`,`←`],[`uarr`,`↑`],[`rarr`,`→`],[`darr`,`↓`],[`harr`,`↔`],[`crarr`,`↵`],[`lArr`,`⇐`],[`uArr`,`⇑`],[`rArr`,`⇒`],[`dArr`,`⇓`],[`hArr`,`⇔`],[`forall`,`∀`],[`part`,`∂`],[`exist`,`∃`],[`empty`,`∅`],[`nabla`,`∇`],[`isin`,`∈`],[`notin`,`∉`],[`ni`,`∋`],[`prod`,`∏`],[`sum`,`∑`],[`minus`,`−`],[`lowast`,`∗`],[`radic`,`√`],[`prop`,`∝`],[`infin`,`∞`],[`ang`,`∠`],[`and`,`∧`],[`or`,`∨`],[`cap`,`∩`],[`cup`,`∪`],[`int`,`∫`],[`there4`,`∴`],[`sim`,`∼`],[`cong`,`≅`],[`asymp`,`≈`],[`ne`,`≠`],[`equiv`,`≡`],[`le`,`≤`],[`ge`,`≥`],[`sub`,`⊂`],[`sup`,`⊃`],[`nsub`,`⊄`],[`sube`,`⊆`],[`supe`,`⊇`],[`oplus`,`⊕`],[`otimes`,`⊗`],[`perp`,`⊥`],[`sdot`,`⋅`],[`lceil`,`⌈`],[`rceil`,`⌉`],[`lfloor`,`⌊`],[`rfloor`,`⌋`],[`lang`,`〈`],[`rang`,`〉`],[`loz`,`◊`],[`spades`,`♠`],[`clubs`,`♣`],[`hearts`,`♥`],[`diams`,`♦`]]);function g3(e){let[t,n]=_3(e.jsxPragma||`React.createElement`),[r,i]=_3(e.jsxFragmentPragma||`React.Fragment`);return{base:t,suffix:n,fragmentBase:r,fragmentSuffix:i}}function _3(e){let t=e.indexOf(`.`);return t===-1&&(t=e.length),[e.slice(0,t),e.slice(t)]}var v3=class{getPrefixCode(){return``}getHoistedCode(){return``}getSuffixCode(){return``}},y3=class e extends v3{__init(){this.lastLineNumber=1}__init2(){this.lastIndex=0}__init3(){this.filenameVarName=null}__init4(){this.esmAutomaticImportNameResolutions={}}__init5(){this.cjsAutomaticModuleNameResolutions={}}constructor(t,n,r,i,a){super(),this.rootTransformer=t,this.tokens=n,this.importProcessor=r,this.nameManager=i,this.options=a,e.prototype.__init.call(this),e.prototype.__init2.call(this),e.prototype.__init3.call(this),e.prototype.__init4.call(this),e.prototype.__init5.call(this),this.jsxPragmaInfo=g3(a),this.isAutomaticRuntime=a.jsxRuntime===`automatic`,this.jsxImportSource=a.jsxImportSource||`react`}process(){return this.tokens.matches1(F.jsxTagStart)?(this.processJSXTag(),!0):!1}getPrefixCode(){let e=``;if(this.filenameVarName&&(e+=`const ${this.filenameVarName} = ${JSON.stringify(this.options.filePath||``)};`),this.isAutomaticRuntime){if(this.importProcessor)for(let[t,n]of Object.entries(this.cjsAutomaticModuleNameResolutions))e+=`var ${n} = require("${t}");`;else{let{createElement:t,...n}=this.esmAutomaticImportNameResolutions;t&&(e+=`import {createElement as ${t}} from "${this.jsxImportSource}";`);let r=Object.entries(n).map(([e,t])=>`${e} as ${t}`).join(`, `);if(r){let t=this.jsxImportSource+(this.options.production?`/jsx-runtime`:`/jsx-dev-runtime`);e+=`import {${r}} from "${t}";`}}}return e}processJSXTag(){let{jsxRole:e,start:t}=this.tokens.currentToken(),n=this.options.production?null:this.getElementLocationCode(t);this.isAutomaticRuntime&&e!==e4.KeyAfterPropSpread?this.transformTagToJSXFunc(n,e):this.transformTagToCreateElement(n)}getElementLocationCode(e){return`lineNumber: ${this.getLineNumberForIndex(e)}`}getLineNumberForIndex(e){let t=this.tokens.code;for(;this.lastIndex<e&&this.lastIndex<t.length;)t[this.lastIndex]===`
`&&this.lastLineNumber++,this.lastIndex++;return this.lastLineNumber}transformTagToJSXFunc(e,t){let n=t===e4.StaticChildren;this.tokens.replaceToken(this.getJSXFuncInvocationCode(n));let r=null;if(this.tokens.matches1(F.jsxTagEnd))this.tokens.replaceToken(`${this.getFragmentCode()}, {`),this.processAutomaticChildrenAndEndProps(t);else{if(this.processTagIntro(),this.tokens.appendCode(`, {`),r=this.processProps(!0),this.tokens.matches2(F.slash,F.jsxTagEnd))this.tokens.appendCode(`}`);else if(this.tokens.matches1(F.jsxTagEnd))this.tokens.removeToken(),this.processAutomaticChildrenAndEndProps(t);else throw Error(`Expected either /> or > at the end of the tag.`);r&&this.tokens.appendCode(`, ${r}`)}for(this.options.production||(r===null&&this.tokens.appendCode(`, void 0`),this.tokens.appendCode(`, ${n}, ${this.getDevSource(e)}, this`)),this.tokens.removeInitialToken();!this.tokens.matches1(F.jsxTagEnd);)this.tokens.removeToken();this.tokens.replaceToken(`)`)}transformTagToCreateElement(e){if(this.tokens.replaceToken(this.getCreateElementInvocationCode()),this.tokens.matches1(F.jsxTagEnd))this.tokens.replaceToken(`${this.getFragmentCode()}, null`),this.processChildren(!0);else if(this.processTagIntro(),this.processPropsObjectWithDevInfo(e),!this.tokens.matches2(F.slash,F.jsxTagEnd)){if(this.tokens.matches1(F.jsxTagEnd))this.tokens.removeToken(),this.processChildren(!0);else throw Error(`Expected either /> or > at the end of the tag.`)}for(this.tokens.removeInitialToken();!this.tokens.matches1(F.jsxTagEnd);)this.tokens.removeToken();this.tokens.replaceToken(`)`)}getJSXFuncInvocationCode(e){return this.options.production?e?this.claimAutoImportedFuncInvocation(`jsxs`,`/jsx-runtime`):this.claimAutoImportedFuncInvocation(`jsx`,`/jsx-runtime`):this.claimAutoImportedFuncInvocation(`jsxDEV`,`/jsx-dev-runtime`)}getCreateElementInvocationCode(){if(this.isAutomaticRuntime)return this.claimAutoImportedFuncInvocation(`createElement`,``);{let{jsxPragmaInfo:e}=this;return`${this.importProcessor&&this.importProcessor.getIdentifierReplacement(e.base)||e.base}${e.suffix}(`}}getFragmentCode(){if(this.isAutomaticRuntime)return this.claimAutoImportedName(`Fragment`,this.options.production?`/jsx-runtime`:`/jsx-dev-runtime`);{let{jsxPragmaInfo:e}=this;return(this.importProcessor&&this.importProcessor.getIdentifierReplacement(e.fragmentBase)||e.fragmentBase)+e.fragmentSuffix}}claimAutoImportedFuncInvocation(e,t){let n=this.claimAutoImportedName(e,t);return this.importProcessor?`${n}.call(void 0, `:`${n}(`}claimAutoImportedName(e,t){if(this.importProcessor){let n=this.jsxImportSource+t;return this.cjsAutomaticModuleNameResolutions[n]||(this.cjsAutomaticModuleNameResolutions[n]=this.importProcessor.getFreeIdentifierForPath(n)),`${this.cjsAutomaticModuleNameResolutions[n]}.${e}`}return this.esmAutomaticImportNameResolutions[e]||(this.esmAutomaticImportNameResolutions[e]=this.nameManager.claimFreeName(`_${e}`)),this.esmAutomaticImportNameResolutions[e]}processTagIntro(){let e=this.tokens.currentIndex()+1;for(;this.tokens.tokens[e].isType||!this.tokens.matches2AtIndex(e-1,F.jsxName,F.jsxName)&&!this.tokens.matches2AtIndex(e-1,F.greaterThan,F.jsxName)&&!this.tokens.matches1AtIndex(e,F.braceL)&&!this.tokens.matches1AtIndex(e,F.jsxTagEnd)&&!this.tokens.matches2AtIndex(e,F.slash,F.jsxTagEnd);)e++;if(e===this.tokens.currentIndex()+1){let e=this.tokens.identifierName();b3(e)&&this.tokens.replaceToken(`'${e}'`)}for(;this.tokens.currentIndex()<e;)this.rootTransformer.processToken()}processPropsObjectWithDevInfo(e){let t=this.options.production?``:`__self: this, __source: ${this.getDevSource(e)}`;!this.tokens.matches1(F.jsxName)&&!this.tokens.matches1(F.braceL)?t?this.tokens.appendCode(`, {${t}}`):this.tokens.appendCode(`, null`):(this.tokens.appendCode(`, {`),this.processProps(!1),t?this.tokens.appendCode(` ${t}}`):this.tokens.appendCode(`}`))}processProps(e){let t=null;for(;;){if(this.tokens.matches2(F.jsxName,F.eq)){let n=this.tokens.identifierName();if(e&&n===`key`){t!==null&&this.tokens.appendCode(t.replace(/[^\n]/g,``)),this.tokens.removeToken(),this.tokens.removeToken();let e=this.tokens.snapshot();this.processPropValue(),t=this.tokens.dangerouslyGetAndRemoveCodeSinceSnapshot(e);continue}this.processPropName(n),this.tokens.replaceToken(`: `),this.processPropValue()}else if(this.tokens.matches1(F.jsxName)){let e=this.tokens.identifierName();this.processPropName(e),this.tokens.appendCode(`: true`)}else if(this.tokens.matches1(F.braceL))this.tokens.replaceToken(``),this.rootTransformer.processBalancedCode(),this.tokens.replaceToken(``);else break;this.tokens.appendCode(`,`)}return t}processPropName(e){e.includes(`-`)?this.tokens.replaceToken(`'${e}'`):this.tokens.copyToken()}processPropValue(){this.tokens.matches1(F.braceL)?(this.tokens.replaceToken(``),this.rootTransformer.processBalancedCode(),this.tokens.replaceToken(``)):this.tokens.matches1(F.jsxTagStart)?this.processJSXTag():this.processStringPropValue()}processStringPropValue(){let e=this.tokens.currentToken(),t=this.tokens.code.slice(e.start+1,e.end-1),n=S3(t),r=C3(t);this.tokens.replaceToken(r+n)}processAutomaticChildrenAndEndProps(e){e===e4.StaticChildren?(this.tokens.appendCode(` children: [`),this.processChildren(!1),this.tokens.appendCode(`]}`)):(e===e4.OneChild&&this.tokens.appendCode(` children: `),this.processChildren(!1),this.tokens.appendCode(`}`))}processChildren(e){let t=e;for(;;){if(this.tokens.matches2(F.jsxTagStart,F.slash))return;let e=!1;if(this.tokens.matches1(F.braceL))this.tokens.matches2(F.braceL,F.braceR)?(this.tokens.replaceToken(``),this.tokens.replaceToken(``)):(this.tokens.replaceToken(t?`, `:``),this.rootTransformer.processBalancedCode(),this.tokens.replaceToken(``),e=!0);else if(this.tokens.matches1(F.jsxTagStart))this.tokens.appendCode(t?`, `:``),this.processJSXTag(),e=!0;else if(this.tokens.matches1(F.jsxText)||this.tokens.matches1(F.jsxEmptyText))e=this.processChildTextElement(t);else throw Error(`Unexpected token when processing JSX children.`);e&&(t=!0)}}processChildTextElement(e){let t=this.tokens.currentToken(),n=this.tokens.code.slice(t.start,t.end),r=S3(n),i=x3(n);return i===`""`?(this.tokens.replaceToken(r),!1):(this.tokens.replaceToken(`${e?`, `:``}${i}${r}`),!0)}getDevSource(e){return`{fileName: ${this.getFilenameVarName()}, ${e}}`}getFilenameVarName(){return this.filenameVarName||=this.nameManager.claimFreeName(`_jsxFileName`),this.filenameVarName}};function b3(e){let t=e.charCodeAt(0);return t>=I.lowercaseA&&t<=I.lowercaseZ}function x3(e){let t=``,n=``,r=!1,i=!1;for(let a=0;a<e.length;a++){let o=e[a];if(o===` `||o===`	`||o===`\r`)r||(n+=o);else if(o===`
`)n=``,r=!0;else{if(i&&r&&(t+=` `),t+=n,n=``,o===`&`){let{entity:n,newI:r}=w3(e,a+1);a=r-1,t+=n}else t+=o;i=!0,r=!1}}return r||(t+=n),JSON.stringify(t)}function S3(e){let t=0,n=0;for(let r of e)r===`
`?(t++,n=0):r===` `&&n++;return`
`.repeat(t)+` `.repeat(n)}function C3(e){let t=``;for(let n=0;n<e.length;n++){let r=e[n];if(r===`
`){if(/\s/.test(e[n+1]))for(t+=` `;n<e.length&&/\s/.test(e[n+1]);)n++;else t+=`
`}else if(r===`&`){let{entity:r,newI:i}=w3(e,n+1);t+=r,n=i-1}else t+=r}return JSON.stringify(t)}function w3(e,t){let n=``,r=0,i,a=t;if(e[a]===`#`){let t=10,n;if(a++,e[a]===`x`)for(t=16,a++,n=a;a<e.length&&E3(e.charCodeAt(a));)a++;else for(n=a;a<e.length&&T3(e.charCodeAt(a));)a++;if(e[a]===`;`){let r=e.slice(n,a);r&&(a++,i=String.fromCodePoint(parseInt(r,t)))}}else for(;a<e.length&&r++<10;){let t=e[a];if(a++,t===`;`){i=h3.get(n);break}n+=t}return i?{entity:i,newI:a}:{entity:`&`,newI:t}}function T3(e){return e>=I.digit0&&e<=I.digit9}function E3(e){return e>=I.digit0&&e<=I.digit9||e>=I.lowercaseA&&e<=I.lowercaseF||e>=I.uppercaseA&&e<=I.uppercaseF}function e6(e,t){let n=g3(t),r=new Set;for(let t=0;t<e.tokens.length;t++){let i=e.tokens[t];i.type!==F.name||i.isType||i.identifierRole!==W.Access&&i.identifierRole!==W.ObjectShorthand&&i.identifierRole!==W.ExportAccess||i.shadowsGlobal||r.add(e.identifierNameForToken(i)),i.type===F.jsxTagStart&&r.add(n.base),i.type===F.jsxTagStart&&t+1<e.tokens.length&&e.tokens[t+1].type===F.jsxTagEnd&&(r.add(n.base),r.add(n.fragmentBase)),i.type===F.jsxName&&i.identifierRole===W.Access&&(b3(e.identifierNameForToken(i))&&e.tokens[t+1].type!==F.dot||r.add(e.identifierNameForToken(i)))}return r}var t6=class e{__init(){this.nonTypeIdentifiers=new Set}__init2(){this.importInfoByPath=new Map}__init3(){this.importsToReplace=new Map}__init4(){this.identifierReplacements=new Map}__init5(){this.exportBindingsByLocalName=new Map}constructor(t,n,r,i,a,o,s){this.nameManager=t,this.tokens=n,this.enableLegacyTypeScriptModuleInterop=r,this.options=i,this.isTypeScriptTransformEnabled=a,this.keepUnusedImports=o,this.helperManager=s,e.prototype.__init.call(this),e.prototype.__init2.call(this),e.prototype.__init3.call(this),e.prototype.__init4.call(this),e.prototype.__init5.call(this)}preprocessTokens(){for(let e=0;e<this.tokens.tokens.length;e++)this.tokens.matches1AtIndex(e,F._import)&&!this.tokens.matches3AtIndex(e,F._import,F.name,F.eq)&&this.preprocessImportAtIndex(e),this.tokens.matches1AtIndex(e,F._export)&&!this.tokens.matches2AtIndex(e,F._export,F.eq)&&this.preprocessExportAtIndex(e);this.generateImportReplacements()}pruneTypeOnlyImports(){this.nonTypeIdentifiers=e6(this.tokens,this.options);for(let[e,t]of this.importInfoByPath.entries())t.hasBareImport||t.hasStarExport||t.exportStarNames.length>0||t.namedExports.length>0||[...t.defaultNames,...t.wildcardNames,...t.namedImports.map(({localName:e})=>e)].every(e=>this.shouldAutomaticallyElideImportedName(e))&&this.importsToReplace.set(e,``)}shouldAutomaticallyElideImportedName(e){return this.isTypeScriptTransformEnabled&&!this.keepUnusedImports&&!this.nonTypeIdentifiers.has(e)}generateImportReplacements(){for(let[e,t]of this.importInfoByPath.entries()){let{defaultNames:n,wildcardNames:r,namedImports:i,namedExports:a,exportStarNames:o,hasStarExport:s}=t;if(n.length===0&&r.length===0&&i.length===0&&a.length===0&&o.length===0&&!s){this.importsToReplace.set(e,`require('${e}');`);continue}let c=this.getFreeIdentifierForPath(e),l;l=this.enableLegacyTypeScriptModuleInterop?c:r.length>0?r[0]:this.getFreeIdentifierForPath(e);let u=`var ${c} = require('${e}');`;if(r.length>0)for(let e of r){let t=this.enableLegacyTypeScriptModuleInterop?c:`${this.helperManager.getHelperName(`interopRequireWildcard`)}(${c})`;u+=` var ${e} = ${t};`}else o.length>0&&l!==c?u+=` var ${l} = ${this.helperManager.getHelperName(`interopRequireWildcard`)}(${c});`:n.length>0&&l!==c&&(u+=` var ${l} = ${this.helperManager.getHelperName(`interopRequireDefault`)}(${c});`);for(let{importedName:e,localName:t}of a)u+=` ${this.helperManager.getHelperName(`createNamedExportFrom`)}(${c}, '${t}', '${e}');`;for(let e of o)u+=` exports.${e} = ${l};`;s&&(u+=` ${this.helperManager.getHelperName(`createStarExport`)}(${c});`),this.importsToReplace.set(e,u);for(let e of n)this.identifierReplacements.set(e,`${l}.default`);for(let{importedName:e,localName:t}of i)this.identifierReplacements.set(t,`${c}.${e}`)}}getFreeIdentifierForPath(e){let t=e.split(`/`),n=t[t.length-1].replace(/\W/g,``);return this.nameManager.claimFreeName(`_${n}`)}preprocessImportAtIndex(e){let t=[],n=[],r=[];if(e++,(this.tokens.matchesContextualAtIndex(e,P._type)||this.tokens.matches1AtIndex(e,F._typeof))&&!this.tokens.matches1AtIndex(e+1,F.comma)&&!this.tokens.matchesContextualAtIndex(e+1,P._from)||this.tokens.matches1AtIndex(e,F.parenL))return;if(this.tokens.matches1AtIndex(e,F.name)&&(t.push(this.tokens.identifierNameAtIndex(e)),e++,this.tokens.matches1AtIndex(e,F.comma)&&e++),this.tokens.matches1AtIndex(e,F.star)&&(e+=2,n.push(this.tokens.identifierNameAtIndex(e)),e++),this.tokens.matches1AtIndex(e,F.braceL)){let n=this.getNamedImports(e+1);e=n.newIndex;for(let e of n.namedImports)e.importedName==="default"?t.push(e.localName):r.push(e)}if(this.tokens.matchesContextualAtIndex(e,P._from)&&e++,!this.tokens.matches1AtIndex(e,F.string))throw Error(`Expected string token at the end of import statement.`);let i=this.tokens.stringValueAtIndex(e),a=this.getImportInfo(i);a.defaultNames.push(...t),a.wildcardNames.push(...n),a.namedImports.push(...r),t.length===0&&n.length===0&&r.length===0&&(a.hasBareImport=!0)}preprocessExportAtIndex(e){if(this.tokens.matches2AtIndex(e,F._export,F._var)||this.tokens.matches2AtIndex(e,F._export,F._let)||this.tokens.matches2AtIndex(e,F._export,F._const))this.preprocessVarExportAtIndex(e);else if(this.tokens.matches2AtIndex(e,F._export,F._function)||this.tokens.matches2AtIndex(e,F._export,F._class)){let t=this.tokens.identifierNameAtIndex(e+2);this.addExportBinding(t,t)}else if(this.tokens.matches3AtIndex(e,F._export,F.name,F._function)){let t=this.tokens.identifierNameAtIndex(e+3);this.addExportBinding(t,t)}else this.tokens.matches2AtIndex(e,F._export,F.braceL)?this.preprocessNamedExportAtIndex(e):this.tokens.matches2AtIndex(e,F._export,F.star)&&this.preprocessExportStarAtIndex(e)}preprocessVarExportAtIndex(e){let t=0;for(let n=e+2;;n++)if(this.tokens.matches1AtIndex(n,F.braceL)||this.tokens.matches1AtIndex(n,F.dollarBraceL)||this.tokens.matches1AtIndex(n,F.bracketL))t++;else if(this.tokens.matches1AtIndex(n,F.braceR)||this.tokens.matches1AtIndex(n,F.bracketR))t--;else if(t===0&&!this.tokens.matches1AtIndex(n,F.name))break;else if(this.tokens.matches1AtIndex(1,F.eq)){let e=this.tokens.currentToken().rhsEndIndex;if(e==null)throw Error(`Expected = token with an end index.`);n=e-1}else if(t4(this.tokens.tokens[n])){let e=this.tokens.identifierNameAtIndex(n);this.identifierReplacements.set(e,`exports.${e}`)}}preprocessNamedExportAtIndex(e){e+=2;let{newIndex:t,namedImports:n}=this.getNamedImports(e);if(e=t,this.tokens.matchesContextualAtIndex(e,P._from))e++;else{for(let{importedName:e,localName:t}of n)this.addExportBinding(e,t);return}if(!this.tokens.matches1AtIndex(e,F.string))throw Error(`Expected string token at the end of import statement.`);let r=this.tokens.stringValueAtIndex(e);this.getImportInfo(r).namedExports.push(...n)}preprocessExportStarAtIndex(e){let t=null;if(this.tokens.matches3AtIndex(e,F._export,F.star,F._as)?(e+=3,t=this.tokens.identifierNameAtIndex(e),e+=2):e+=3,!this.tokens.matches1AtIndex(e,F.string))throw Error(`Expected string token at the end of star export statement.`);let n=this.tokens.stringValueAtIndex(e),r=this.getImportInfo(n);t===null?r.hasStarExport=!0:r.exportStarNames.push(t)}getNamedImports(e){let t=[];for(;;){if(this.tokens.matches1AtIndex(e,F.braceR)){e++;break}let n=p3(this.tokens,e);if(e=n.endIndex,n.isType||t.push({importedName:n.leftName,localName:n.rightName}),this.tokens.matches2AtIndex(e,F.comma,F.braceR)){e+=2;break}if(this.tokens.matches1AtIndex(e,F.braceR)){e++;break}if(this.tokens.matches1AtIndex(e,F.comma))e++;else throw Error(`Unexpected token: ${JSON.stringify(this.tokens.tokens[e])}`)}return{newIndex:e,namedImports:t}}getImportInfo(e){let t=this.importInfoByPath.get(e);if(t)return t;let n={defaultNames:[],wildcardNames:[],namedImports:[],namedExports:[],hasBareImport:!1,exportStarNames:[],hasStarExport:!1};return this.importInfoByPath.set(e,n),n}addExportBinding(e,t){this.exportBindingsByLocalName.has(e)||this.exportBindingsByLocalName.set(e,[]),this.exportBindingsByLocalName.get(e).push(t)}claimImportCode(e){let t=this.importsToReplace.get(e);return this.importsToReplace.set(e,``),t||``}getIdentifierReplacement(e){return this.identifierReplacements.get(e)||null}resolveExportBinding(e){let t=this.exportBindingsByLocalName.get(e);return!t||t.length===0?null:t.map(e=>`exports.${e}`).join(` = `)}getGlobalNames(){return new Set([...this.identifierReplacements.keys(),...this.exportBindingsByLocalName.keys()])}},n6=44,r6=59,i6=`ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/`,a6=new Uint8Array(64),o6=new Uint8Array(128);for(let e=0;e<i6.length;e++){let t=i6.charCodeAt(e);a6[e]=t,o6[t]=e}function s6(e,t,n){let r=t-n;r=r<0?-r<<1|1:r<<1;do{let t=r&31;(r>>>=5)>0&&(t|=32),e.write(a6[t])}while(r>0);return t}var c6=16384,l6=typeof TextDecoder<`u`?new TextDecoder:typeof Buffer<`u`?{decode(e){return Buffer.from(e.buffer,e.byteOffset,e.byteLength).toString()}}:{decode(e){let t=``;for(let n=0;n<e.length;n++)t+=String.fromCharCode(e[n]);return t}},u6=class{constructor(){this.pos=0,this.out=``,this.buffer=new Uint8Array(c6)}write(e){let{buffer:t}=this;t[this.pos++]=e,this.pos===c6&&(this.out+=l6.decode(t),this.pos=0)}flush(){let{buffer:e,out:t,pos:n}=this;return n>0?t+l6.decode(e.subarray(0,n)):t}};function d6(e){let t=new u6,n=0,r=0,i=0,a=0;for(let o=0;o<e.length;o++){let s=e[o];if(o>0&&t.write(r6),s.length===0)continue;let c=0;for(let e=0;e<s.length;e++){let o=s[e];e>0&&t.write(n6),c=s6(t,o[0],c),o.length!==1&&(n=s6(t,o[1],n),r=s6(t,o[2],r),i=s6(t,o[3],i),o.length!==4&&(a=s6(t,o[4],a)))}}return t.flush()}var f6=`ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/`,p6=new Uint8Array(64),m6=new Uint8Array(128);for(let e=0;e<f6.length;e++){let t=f6.charCodeAt(e);p6[e]=t,m6[t]=e}t(((e,t,n)=>{var r;(function(n,i){typeof e==`object`&&t!==void 0?t.exports=i():typeof r==`function`&&r.amd?r(i):(n=typeof globalThis<`u`?globalThis:n||self,n.resolveURI=i())})(n,(function(){let e=/^[\w+.-]+:\/\//,t=/^([\w+.-]+:)\/\/([^@/#?]*@)?([^:/#?]*)(:\d+)?(\/[^#?]*)?(\?[^#]*)?(#.*)?/,n=/^file:(?:\/\/((?![a-z]:)[^/#?]*)?)?(\/?[^#?]*)(\?[^#]*)?(#.*)?/i;function r(e){return e.startsWith(`/`)}function i(e){return/^[.?#]/.test(e)}function a(e){let n=t.exec(e);return o(n[1],n[2]||``,n[3],n[4]||``,n[5]||`/`,n[6]||``,n[7]||``)}function o(e,t,n,r,i,a,o){return{scheme:e,user:t,host:n,port:r,path:i,query:a,hash:o,type:7}}function s(t){if(t.startsWith(`//`)){let e=a(`http:`+t);return e.scheme=``,e.type=6,e}if(r(t)){let e=a(`http://foo.com`+t);return e.scheme=``,e.host=``,e.type=5,e}if(t.startsWith(`file:`))return function(e){let t=n.exec(e),i=t[2];return o(`file:`,``,t[1]||``,``,r(i)?i:`/`+i,t[3]||``,t[4]||``)}(t);if(function(t){return e.test(t)}(t))return a(t);let i=a(`http://foo.com/`+t);return i.scheme=``,i.host=``,i.type=t?t.startsWith(`?`)?3:t.startsWith(`#`)?2:4:1,i}function c(e){if(e.endsWith(`/..`))return e;let t=e.lastIndexOf(`/`);return e.slice(0,t+1)}function l(e,t){u(t,t.type),e.path=e.path===`/`?t.path:c(t.path)+e.path}function u(e,t){let n=t<=4,r=e.path.split(`/`),i=1,a=0,o=!1;for(let e=1;e<r.length;e++){let t=r[e];t?(o=!1,t!==`.`&&(t===`..`?a?(o=!0,a--,i--):n&&(r[i++]=t):(r[i++]=t,a++))):o=!0}let s=``;for(let e=1;e<i;e++)s+=`/`+r[e];(!s||o&&!s.endsWith(`/..`))&&(s+=`/`),e.path=s}return function(e,t){if(!e&&!t)return``;let n=s(e),r=n.type;if(t&&r!==7){let e=s(t),i=e.type;switch(r){case 1:n.hash=e.hash;case 2:n.query=e.query;case 3:case 4:l(n,e);case 5:n.user=e.user,n.host=e.host,n.port=e.port;case 6:n.scheme=e.scheme}i>r&&(r=i)}u(n,r);let a=n.query+n.hash;switch(r){case 2:case 3:return a;case 4:{let r=n.path.slice(1);return r?i(t||e)&&!i(r)?`./`+r+a:r+a:a||`.`}case 5:return n.path+a;default:return n.scheme+`//`+n.user+n.host+n.port+n.path+a}}}))}))();var h6=class{constructor(){this._indexes={__proto__:null},this.array=[]}};function g6(e){return e}function _6(e,t){let n=function(e,t){return g6(e)._indexes[t]}(e,t);if(n!==void 0)return n;let{array:r,_indexes:i}=g6(e);return i[t]=r.push(t)-1}var v6=0,y6=1,b6=2,x6=3,S6=4,C6=-1,w6=class{constructor({file:e,sourceRoot:t}={}){this._names=new h6,this._sources=new h6,this._sourcesContent=[],this._mappings=[],this.file=e,this.sourceRoot=t,this._ignoreList=new h6}};function T6(e){return e}var E6=(e,t,n,r,i,a,o,s)=>tb(!0,e,t,n,r,i,a,o,s);function eb(e){let t=function(e){let{_mappings:t,_sources:n,_sourcesContent:r,_names:i,_ignoreList:a}=T6(e);return ib(t),{version:3,file:e.file||void 0,names:i.array,sourceRoot:e.sourceRoot||void 0,sources:n.array,sourcesContent:r,mappings:t,ignoreList:a.array}}(e);return Object.assign({},t,{mappings:d6(t.mappings)})}function tb(e,t,n,r,i,a,o,s,c){let{_mappings:l,_sources:u,_sourcesContent:d,_names:f}=T6(t),p=function(e,t){for(let n=e.length;n<=t;n++)e[n]=[];return e[t]}(l,n),m=nb(p,r);if(!i)return e&&function(e,t){return t===0||e[t-1].length===1}(p,m)?void 0:rb(p,m,[r]);let h=_6(u,i),g=s?_6(f,s):C6;if(h===d.length&&(d[h]=c??null),!(e&&ab(p,m,h,a,o,g)))return rb(p,m,s?[r,h,a,o,g]:[r,h,a,o])}function nb(e,t){let n=e.length;for(let r=n-1;r>=0&&!(t>=e[r][v6]);n=r--);return n}function rb(e,t,n){for(let n=e.length;n>t;n--)e[n]=e[n-1];e[t]=n}function ib(e){let{length:t}=e,n=t;for(let t=n-1;t>=0&&!(e[t].length>0);n=t,t--);n<t&&(e.length=n)}function ab(e,t,n,r,i,a){if(t===0)return!1;let o=e[t-1];return o.length!==1&&n===o[y6]&&r===o[b6]&&i===o[x6]&&a===(o.length===5?o[S6]:C6)}function ob({code:e,mappings:t},n,r,i,a){let o=sb(i,a),s=new w6({file:r.compiledFilename}),c=0,l=t[0];for(;l===void 0&&c<t.length-1;)c++,l=t[c];let u=0,d=0;l!==d&&E6(s,u,0,n,u,0);for(let r=0;r<e.length;r++){if(r===l){let e=l-d,i=o[c];for(E6(s,u,e,n,u,i);(l===r||l===void 0)&&c<t.length-1;)c++,l=t[c]}e.charCodeAt(r)===I.lineFeed&&(u++,d=r+1,l!==d&&E6(s,u,0,n,u,0))}let{sourceRoot:f,sourcesContent:p,...m}=eb(s);return m}function sb(e,t){let n=Array(t.length),r=0,i=t[r].start,a=0;for(let o=0;o<e.length;o++)o===i&&(n[r]=i-a,r++,i=t[r].start),e.charCodeAt(o)===I.lineFeed&&(a=o+1);return n}var cb={require:`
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
  `},lb=class e{__init(){this.helperNames={}}__init2(){this.createRequireName=null}constructor(t){this.nameManager=t,e.prototype.__init.call(this),e.prototype.__init2.call(this)}getHelperName(e){let t=this.helperNames[e];return t||(t=this.nameManager.claimFreeName(`_${e}`),this.helperNames[e]=t,t)}emitHelpers(){let e=``;this.helperNames.optionalChainDelete&&this.getHelperName(`optionalChain`),this.helperNames.asyncOptionalChainDelete&&this.getHelperName(`asyncOptionalChain`);for(let[t,n]of Object.entries(cb)){let r=this.helperNames[t],i=n;t===`optionalChainDelete`?i=i.replace(`OPTIONAL_CHAIN_NAME`,this.helperNames.optionalChain):t===`asyncOptionalChainDelete`?i=i.replace(`ASYNC_OPTIONAL_CHAIN_NAME`,this.helperNames.asyncOptionalChain):t===`require`&&(this.createRequireName===null&&(this.createRequireName=this.nameManager.claimFreeName(`_createRequire`)),i=i.replace(/CREATE_REQUIRE_NAME/g,this.createRequireName)),r&&(e+=` `,e+=i.replace(t,r).replace(/\s+/g,` `).trim())}return e}};function ub(e,t,n){db(e,n)&&fb(e,t,n)}function db(e,t){for(let n of e.tokens)if(n.type===F.name&&!n.isType&&n4(n)&&t.has(e.identifierNameForToken(n)))return!0;return!1}function fb(e,t,n){let r=[],i=t.length-1;for(let a=e.tokens.length-1;;a--){for(;r.length>0&&r[r.length-1].startTokenIndex===a+1;)r.pop();for(;i>=0&&t[i].endTokenIndex===a+1;)r.push(t[i]),i--;if(a<0)break;let o=e.tokens[a],s=e.identifierNameForToken(o);if(r.length>1&&!o.isType&&o.type===F.name&&n.has(s)){if(i4(o))pb(r[r.length-1],e,s);else if(a4(o)){let t=r.length-1;for(;t>0&&!r[t].isFunctionScope;)t--;if(t<0)throw Error(`Did not find parent function scope.`);pb(r[t],e,s)}}}if(r.length>0)throw Error(`Expected empty scope stack after processing file.`)}function pb(e,t,n){for(let r=e.startTokenIndex;r<e.endTokenIndex;r++){let e=t.tokens[r];(e.type===F.name||e.type===F.jsxName)&&t.identifierNameForToken(e)===n&&(e.shadowsGlobal=!0)}}function mb(e,t){let n=[];for(let r of t)r.type===F.name&&n.push(e.slice(r.start,r.end));return n}var hb=class e{__init(){this.usedNames=new Set}constructor(t,n){e.prototype.__init.call(this),this.usedNames=new Set(mb(t,n))}claimFreeName(e){let t=this.findFreeName(e);return this.usedNames.add(t),t}findFreeName(e){if(!this.usedNames.has(e))return e;let t=2;for(;this.usedNames.has(e+String(t));)t++;return e+String(t)}},gb=t(((e,t,n)=>{var r=n&&n.__extends||(function(){var e=function(t,n){return e=Object.setPrototypeOf||{__proto__:[]}instanceof Array&&function(e,t){e.__proto__=t}||function(e,t){for(var n in t)t.hasOwnProperty(n)&&(e[n]=t[n])},e(t,n)};return function(t,n){e(t,n);function r(){this.constructor=t}t.prototype=n===null?Object.create(n):(r.prototype=n.prototype,new r)}})();Object.defineProperty(e,"__esModule",{value:!0}),e.DetailContext=e.NoopContext=e.VError=void 0;var i=function(e){r(t,e);function t(n,r){var i=e.call(this,r)||this;return i.path=n,Object.setPrototypeOf(i,t.prototype),i}return t}(Error);e.VError=i,e.NoopContext=function(){function e(){}return e.prototype.fail=function(e,t,n){return!1},e.prototype.unionResolver=function(){return this},e.prototype.createContext=function(){return this},e.prototype.resolveUnion=function(e){},e}();var a=function(){function e(){this._propNames=[``],this._messages=[null],this._score=0}return e.prototype.fail=function(e,t,n){return this._propNames.push(e),this._messages.push(t),this._score+=n,!1},e.prototype.unionResolver=function(){return new o},e.prototype.resolveUnion=function(e){for(var t,n,r=e,i=null,a=0,o=r.contexts;a<o.length;a++){var s=o[a];(!i||s._score>=i._score)&&(i=s)}i&&i._score>0&&((t=this._propNames).push.apply(t,i._propNames),(n=this._messages).push.apply(n,i._messages))},e.prototype.getError=function(e){for(var t=[],n=this._propNames.length-1;n>=0;n--){var r=this._propNames[n];e+=typeof r==`number`?`[`+r+`]`:r?`.`+r:``;var a=this._messages[n];a&&t.push(e+` `+a)}return new i(e,t.join(`; `))},e.prototype.getErrorDetail=function(e){for(var t=[],n=this._propNames.length-1;n>=0;n--){var r=this._propNames[n];e+=typeof r==`number`?`[`+r+`]`:r?`.`+r:``;var i=this._messages[n];i&&t.push({path:e,message:i})}for(var a=null,n=t.length-1;n>=0;n--)a&&(t[n].nested=[a]),a=t[n];return a},e}();e.DetailContext=a;var o=function(){function e(){this.contexts=[]}return e.prototype.createContext=function(){var e=new a;return this.contexts.push(e),e},e}()})),_b=t(((e,t,n)=>{var r=n&&n.__extends||(function(){var e=function(t,n){return e=Object.setPrototypeOf||{__proto__:[]}instanceof Array&&function(e,t){e.__proto__=t}||function(e,t){for(var n in t)t.hasOwnProperty(n)&&(e[n]=t[n])},e(t,n)};return function(t,n){e(t,n);function r(){this.constructor=t}t.prototype=n===null?Object.create(n):(r.prototype=n.prototype,new r)}})();Object.defineProperty(e,"__esModule",{value:!0}),e.basicTypes=e.BasicType=e.TParamList=e.TParam=e.param=e.TFunc=e.func=e.TProp=e.TOptional=e.opt=e.TIface=e.iface=e.TEnumLiteral=e.enumlit=e.TEnumType=e.enumtype=e.TIntersection=e.intersection=e.TUnion=e.union=e.TTuple=e.tuple=e.TArray=e.array=e.TLiteral=e.lit=e.TName=e.name=e.TType=void 0;var i=gb(),a=function(){};e.TType=a;function o(e){return typeof e==`string`?c(e):e}function s(e,t){var n=e[t];if(!n)throw Error(`Unknown type `+t);return n}function c(e){return new l(e)}e.name=c;var l=function(e){r(t,e);function t(t){var n=e.call(this)||this;return n.name=t,n._failMsg=`is not a `+t,n}return t.prototype.getChecker=function(e,n,r){var i=this,a=s(e,this.name),o=a.getChecker(e,n,r);return a instanceof v||a instanceof t?o:function(e,t){return o(e,t)?!0:t.fail(null,i._failMsg,0)}},t}(a);e.TName=l,e.lit=function(e){return new u(e)};var u=function(e){r(t,e);function t(t){var n=e.call(this)||this;return n.value=t,n.name=JSON.stringify(t),n._failMsg=`is not `+n.name,n}return t.prototype.getChecker=function(e,t){var n=this;return function(e,t){return e===n.value||t.fail(null,n._failMsg,-1)}},t}(a);e.TLiteral=u,e.array=function(e){return new d(o(e))};var d=function(e){r(t,e);function t(t){var n=e.call(this)||this;return n.ttype=t,n}return t.prototype.getChecker=function(e,t){var n=this.ttype.getChecker(e,t);return function(e,t){if(!Array.isArray(e))return t.fail(null,`is not an array`,0);for(var r=0;r<e.length;r++)if(!n(e[r],t))return t.fail(r,null,1);return!0}},t}(a);e.TArray=d,e.tuple=function(){return new f([...arguments].map(function(e){return o(e)}))};var f=function(e){r(t,e);function t(t){var n=e.call(this)||this;return n.ttypes=t,n}return t.prototype.getChecker=function(e,t){var n=this.ttypes.map(function(n){return n.getChecker(e,t)}),r=function(e,t){if(!Array.isArray(e))return t.fail(null,`is not an array`,0);for(var r=0;r<n.length;r++)if(!n[r](e[r],t))return t.fail(r,null,1);return!0};return t?function(e,t){return r(e,t)?e.length<=n.length||t.fail(n.length,`is extraneous`,2):!1}:r},t}(a);e.TTuple=f,e.union=function(){return new p([...arguments].map(function(e){return o(e)}))};var p=function(e){r(t,e);function t(t){var n=e.call(this)||this;n.ttypes=t;var r=t.map(function(e){return e instanceof l||e instanceof u?e.name:null}).filter(function(e){return e}),i=t.length-r.length;return r.length?(i>0&&r.push(i+` more`),n._failMsg=`is none of `+r.join(`, `)):n._failMsg=`is none of `+i+` types`,n}return t.prototype.getChecker=function(e,t){var n=this,r=this.ttypes.map(function(n){return n.getChecker(e,t)});return function(e,t){for(var i=t.unionResolver(),a=0;a<r.length;a++)if(r[a](e,i.createContext()))return!0;return t.resolveUnion(i),t.fail(null,n._failMsg,0)}},t}(a);e.TUnion=p,e.intersection=function(){return new m([...arguments].map(function(e){return o(e)}))};var m=function(e){r(t,e);function t(t){var n=e.call(this)||this;return n.ttypes=t,n}return t.prototype.getChecker=function(e,t){var n=new Set,r=this.ttypes.map(function(r){return r.getChecker(e,t,n)});return function(e,t){return r.every(function(n){return n(e,t)})?!0:t.fail(null,null,0)}},t}(a);e.TIntersection=m,e.enumtype=function(e){return new h(e)};var h=function(e){r(t,e);function t(t){var n=e.call(this)||this;return n.members=t,n.validValues=new Set,n._failMsg=`is not a valid enum value`,n.validValues=new Set(Object.keys(t).map(function(e){return t[e]})),n}return t.prototype.getChecker=function(e,t){var n=this;return function(e,t){return n.validValues.has(e)?!0:t.fail(null,n._failMsg,0)}},t}(a);e.TEnumType=h,e.enumlit=function(e,t){return new g(e,t)};var g=function(e){r(t,e);function t(t,n){var r=e.call(this)||this;return r.enumName=t,r.prop=n,r._failMsg=`is not `+t+`.`+n,r}return t.prototype.getChecker=function(e,t){var n=this,r=s(e,this.enumName);if(!(r instanceof h))throw Error(`Type `+this.enumName+` used in enumlit is not an enum type`);var i=r.members[this.prop];if(!r.members.hasOwnProperty(this.prop))throw Error(`Unknown value `+this.enumName+`.`+this.prop+` used in enumlit`);return function(e,t){return e===i||t.fail(null,n._failMsg,-1)}},t}(a);e.TEnumLiteral=g,e.iface=function(e,t){return new ee(e,function(e){return Object.keys(e).map(function(t){return function(e,t){return t instanceof te?new ne(e,t.ttype,!0):new ne(e,o(t),!1)}(t,e[t])})}(t))};var ee=function(e){r(t,e);function t(t,n){var r=e.call(this)||this;return r.bases=t,r.props=n,r.propSet=new Set(n.map(function(e){return e.name})),r}return t.prototype.getChecker=function(e,t,n){var r=this,a=this.bases.map(function(n){return s(e,n).getChecker(e,t)}),o=this.props.map(function(n){return n.ttype.getChecker(e,t)}),c=new i.NoopContext,l=this.props.map(function(e,t){return!e.isOpt&&!o[t](void 0,c)}),u=function(e,t){if(typeof e!=`object`||!e)return t.fail(null,`is not an object`,0);for(var n=0;n<a.length;n++)if(!a[n](e,t))return!1;for(var n=0;n<o.length;n++){var i=r.props[n].name,s=e[i];if(s===void 0){if(l[n])return t.fail(i,`is missing`,1)}else if(!o[n](s,t))return t.fail(i,null,1)}return!0};if(!t)return u;var d=this.propSet;return n&&(this.propSet.forEach(function(e){return n.add(e)}),d=n),function(e,t){if(!u(e,t))return!1;for(var n in e)if(!d.has(n))return t.fail(n,`is extraneous`,2);return!0}},t}(a);e.TIface=ee,e.opt=function(e){return new te(o(e))};var te=function(e){r(t,e);function t(t){var n=e.call(this)||this;return n.ttype=t,n}return t.prototype.getChecker=function(e,t){var n=this.ttype.getChecker(e,t);return function(e,t){return e===void 0||n(e,t)}},t}(a);e.TOptional=te;var ne=function(e,t,n){this.name=e,this.ttype=t,this.isOpt=n};e.TProp=ne,e.func=function(e){return new re(new ie([...arguments].slice(1)),o(e))};var re=function(e){r(t,e);function t(t,n){var r=e.call(this)||this;return r.paramList=t,r.result=n,r}return t.prototype.getChecker=function(e,t){return function(e,t){return typeof e==`function`||t.fail(null,`is not a function`,0)}},t}(a);e.TFunc=re,e.param=function(e,t,n){return new _(e,o(t),!!n)};var _=function(e,t,n){this.name=e,this.ttype=t,this.isOpt=n};e.TParam=_;var ie=function(e){r(t,e);function t(t){var n=e.call(this)||this;return n.params=t,n}return t.prototype.getChecker=function(e,t){var n=this,r=this.params.map(function(n){return n.ttype.getChecker(e,t)}),a=new i.NoopContext,o=this.params.map(function(e,t){return!e.isOpt&&!r[t](void 0,a)}),s=function(e,t){if(!Array.isArray(e))return t.fail(null,`is not an array`,0);for(var i=0;i<r.length;i++){var a=n.params[i];if(e[i]===void 0){if(o[i])return t.fail(a.name,`is missing`,1)}else if(!r[i](e[i],t))return t.fail(a.name,null,1)}return!0};return t?function(e,t){return s(e,t)?e.length<=r.length||t.fail(r.length,`is extraneous`,2):!1}:s},t}(a);e.TParamList=ie;var v=function(e){r(t,e);function t(t,n){var r=e.call(this)||this;return r.validator=t,r.message=n,r}return t.prototype.getChecker=function(e,t){var n=this;return function(e,t){return n.validator(e)?!0:t.fail(null,n.message,0)}},t}(a);e.BasicType=v,e.basicTypes={any:new v(function(e){return!0},`is invalid`),number:new v(function(e){return typeof e==`number`},`is not a number`),object:new v(function(e){return typeof e==`object`&&e},`is not an object`),boolean:new v(function(e){return typeof e==`boolean`},`is not a boolean`),string:new v(function(e){return typeof e==`string`},`is not a string`),symbol:new v(function(e){return typeof e==`symbol`},`is not a symbol`),void:new v(function(e){return e==null},`is not void`),undefined:new v(function(e){return e===void 0},`is not undefined`),null:new v(function(e){return e===null},`is not null`),never:new v(function(e){return!1},`is unexpected`),Date:new v(oe(`[object Date]`),`is not a Date`),RegExp:new v(oe(`[object RegExp]`),`is not a RegExp`)};var ae=Object.prototype.toString;function oe(e){return function(t){return typeof t==`object`&&t&&ae.call(t)===e}}typeof Buffer<`u`&&(e.basicTypes.Buffer=new v(function(e){return Buffer.isBuffer(e)},`is not a Buffer`));for(var se=function(t){e.basicTypes[t.name]=new v(function(e){return e instanceof t},`is not a `+t.name)},ce=0,le=[Int8Array,Uint8Array,Uint8ClampedArray,Int16Array,Uint16Array,Int32Array,Uint32Array,Float32Array,Float64Array,ArrayBuffer];ce<le.length;ce++)se(le[ce])})),Q=e(t(((e,t,n)=>{var r=n&&n.__spreadArrays||function(){for(var e=0,t=0,n=arguments.length;t<n;t++)e+=arguments[t].length;for(var r=Array(e),i=0,t=0;t<n;t++)for(var a=arguments[t],o=0,s=a.length;o<s;o++,i++)r[i]=a[o];return r};Object.defineProperty(e,"__esModule",{value:!0}),e.Checker=e.createCheckers=void 0;var i=_b(),a=gb(),o=_b();Object.defineProperty(e,"TArray",{enumerable:!0,get:function(){return o.TArray}}),Object.defineProperty(e,"TEnumType",{enumerable:!0,get:function(){return o.TEnumType}}),Object.defineProperty(e,"TEnumLiteral",{enumerable:!0,get:function(){return o.TEnumLiteral}}),Object.defineProperty(e,"TFunc",{enumerable:!0,get:function(){return o.TFunc}}),Object.defineProperty(e,"TIface",{enumerable:!0,get:function(){return o.TIface}}),Object.defineProperty(e,"TLiteral",{enumerable:!0,get:function(){return o.TLiteral}}),Object.defineProperty(e,"TName",{enumerable:!0,get:function(){return o.TName}}),Object.defineProperty(e,"TOptional",{enumerable:!0,get:function(){return o.TOptional}}),Object.defineProperty(e,"TParam",{enumerable:!0,get:function(){return o.TParam}}),Object.defineProperty(e,"TParamList",{enumerable:!0,get:function(){return o.TParamList}}),Object.defineProperty(e,"TProp",{enumerable:!0,get:function(){return o.TProp}}),Object.defineProperty(e,"TTuple",{enumerable:!0,get:function(){return o.TTuple}}),Object.defineProperty(e,"TType",{enumerable:!0,get:function(){return o.TType}}),Object.defineProperty(e,"TUnion",{enumerable:!0,get:function(){return o.TUnion}}),Object.defineProperty(e,"TIntersection",{enumerable:!0,get:function(){return o.TIntersection}}),Object.defineProperty(e,"array",{enumerable:!0,get:function(){return o.array}}),Object.defineProperty(e,"enumlit",{enumerable:!0,get:function(){return o.enumlit}}),Object.defineProperty(e,"enumtype",{enumerable:!0,get:function(){return o.enumtype}}),Object.defineProperty(e,"func",{enumerable:!0,get:function(){return o.func}}),Object.defineProperty(e,"iface",{enumerable:!0,get:function(){return o.iface}}),Object.defineProperty(e,"lit",{enumerable:!0,get:function(){return o.lit}}),Object.defineProperty(e,"name",{enumerable:!0,get:function(){return o.name}}),Object.defineProperty(e,"opt",{enumerable:!0,get:function(){return o.opt}}),Object.defineProperty(e,"param",{enumerable:!0,get:function(){return o.param}}),Object.defineProperty(e,"tuple",{enumerable:!0,get:function(){return o.tuple}}),Object.defineProperty(e,"union",{enumerable:!0,get:function(){return o.union}}),Object.defineProperty(e,"intersection",{enumerable:!0,get:function(){return o.intersection}}),Object.defineProperty(e,"BasicType",{enumerable:!0,get:function(){return o.BasicType}});var s=gb();Object.defineProperty(e,"VError",{enumerable:!0,get:function(){return s.VError}}),e.createCheckers=function(){for(var e=[...arguments],t=Object.assign.apply(Object,r([{},i.basicTypes],e)),n={},a=0,o=e;a<o.length;a++)for(var s=o[a],l=0,u=Object.keys(s);l<u.length;l++){var d=u[l];n[d]=new c(t,s[d])}return n};var c=function(){function e(e,t,n){if(n===void 0&&(n=`value`),this.suite=e,this.ttype=t,this._path=n,this.props=new Map,t instanceof i.TIface)for(var r=0,a=t.props;r<a.length;r++){var o=a[r];this.props.set(o.name,o.ttype)}this.checkerPlain=this.ttype.getChecker(e,!1),this.checkerStrict=this.ttype.getChecker(e,!0)}return e.prototype.setReportedPath=function(e){this._path=e},e.prototype.check=function(e){return this._doCheck(this.checkerPlain,e)},e.prototype.test=function(e){return this.checkerPlain(e,new a.NoopContext)},e.prototype.validate=function(e){return this._doValidate(this.checkerPlain,e)},e.prototype.strictCheck=function(e){return this._doCheck(this.checkerStrict,e)},e.prototype.strictTest=function(e){return this.checkerStrict(e,new a.NoopContext)},e.prototype.strictValidate=function(e){return this._doValidate(this.checkerStrict,e)},e.prototype.getProp=function(t){var n=this.props.get(t);if(!n)throw Error(`Type has no property `+t);return new e(this.suite,n,this._path+`.`+t)},e.prototype.methodArgs=function(t){var n=this._getMethod(t);return new e(this.suite,n.paramList)},e.prototype.methodResult=function(t){var n=this._getMethod(t);return new e(this.suite,n.result)},e.prototype.getArgs=function(){if(!(this.ttype instanceof i.TFunc))throw Error(`getArgs() applied to non-function`);return new e(this.suite,this.ttype.paramList)},e.prototype.getResult=function(){if(!(this.ttype instanceof i.TFunc))throw Error(`getResult() applied to non-function`);return new e(this.suite,this.ttype.result)},e.prototype.getType=function(){return this.ttype},e.prototype._doCheck=function(e,t){if(!e(t,new a.NoopContext)){var n=new a.DetailContext;throw e(t,n),n.getError(this._path)}},e.prototype._doValidate=function(e,t){if(e(t,new a.NoopContext))return null;var n=new a.DetailContext;return e(t,n),n.getErrorDetail(this._path)},e.prototype._getMethod=function(e){var t=this.props.get(e);if(!t)throw Error(`Type has no property `+e);if(!(t instanceof i.TFunc))throw Error(`Property `+e+` is not a method`);return t},e}();e.Checker=c}))()),vb={Transform:Q.union(Q.lit(`jsx`),Q.lit(`typescript`),Q.lit(`flow`),Q.lit(`imports`),Q.lit(`react-hot-loader`),Q.lit(`jest`)),SourceMapOptions:Q.iface([],{compiledFilename:`string`}),Options:Q.iface([],{transforms:Q.array(`Transform`),disableESTransforms:Q.opt(`boolean`),jsxRuntime:Q.opt(Q.union(Q.lit(`classic`),Q.lit(`automatic`),Q.lit(`preserve`))),production:Q.opt(`boolean`),jsxImportSource:Q.opt(`string`),jsxPragma:Q.opt(`string`),jsxFragmentPragma:Q.opt(`string`),keepUnusedImports:Q.opt(`boolean`),preserveDynamicImport:Q.opt(`boolean`),injectCreateRequireForImportRequire:Q.opt(`boolean`),enableLegacyTypeScriptModuleInterop:Q.opt(`boolean`),enableLegacyBabel5ModuleInterop:Q.opt(`boolean`),sourceMapOptions:Q.opt(`SourceMapOptions`),filePath:Q.opt(`string`)})},{Options:yb}=(0,Q.createCheckers)(vb);function bb(){G(),m7(!1)}function xb(e){G(),Tb(e)}function Sb(e){$(),wb(e)}function Cb(){$(),z.tokens[z.tokens.length-1].identifierRole=W.ImportDeclaration}function wb(e){let t;t=z.scopeDepth===0?W.TopLevelDeclaration:e?W.BlockScopedDeclaration:W.FunctionScopedDeclaration,z.tokens[z.tokens.length-1].identifierRole=t}function Tb(e){switch(z.type){case F._this:{let e=K(0);G(),q(e);return}case F._yield:case F.name:z.type=F.name,Sb(e);return;case F.bracketL:G(),Eb(F.bracketR,e,!0);return;case F.braceL:u9(!0,e);return;default:U()}}function Eb(e,t,n=!1,r=!1,i=0){let a=!0,o=!1,s=z.tokens.length;for(;!J(e)&&!z.error;)if(a?a=!1:(H(F.comma),z.tokens[z.tokens.length-1].contextId=i,!o&&z.tokens[s].isType&&(z.tokens[z.tokens.length-1].isType=!0,o=!0)),!(n&&Y(F.comma))){if(J(e))break;if(Y(F.ellipsis)){xb(t),t8(),J(F.comma),H(e);break}e8(r,t)}}function e8(e,t){e&&a8([P._public,P._protected,P._private,P._readonly,P._override]),n8(t),t8(),n8(t,!0)}function t8(){R?function(){let e=K(0);J(F.question),Y(F.colon)&&nC(),q(e)}():L&&function(){let e=K(0);J(F.question),mx(),q(e)}()}function n8(e,t=!1){if(t||Tb(e),!J(F.eq))return;let n=z.tokens.length-1;m7(),z.tokens[n].rhsEndIndex=z.tokens.length}function r8(){return Y(F.name)}function i8(){let e=z.snapshot();return G(),(Y(F.bracketL)||Y(F.braceL)||Y(F.star)||Y(F.ellipsis)||Y(F.hash)||Y(F.name)||z.type&F.IS_KEYWORD||Y(F.string)||Y(F.num)||Y(F.bigint)||Y(F.decimal))&&!h2()?!0:(z.restoreFromSnapshot(e),!1)}function a8(e){for(;o8(e)!==null;);}function o8(e){if(!Y(F.name))return null;let t=z.contextualKeyword;if(e.indexOf(t)!==-1&&i8()){switch(t){case P._readonly:z.tokens[z.tokens.length-1].type=F._readonly;break;case P._abstract:z.tokens[z.tokens.length-1].type=F._abstract;break;case P._static:z.tokens[z.tokens.length-1].type=F._static;break;case P._public:z.tokens[z.tokens.length-1].type=F._public;break;case P._private:z.tokens[z.tokens.length-1].type=F._private;break;case P._protected:z.tokens[z.tokens.length-1].type=F._protected;break;case P._override:z.tokens[z.tokens.length-1].type=F._override;break;case P._declare:z.tokens[z.tokens.length-1].type=F._declare}return t}return null}function s8(){for($();J(F.dot);)$()}function c8(){s8(),!h2()&&Y(F.lessThan)&&l5()}function l8(){G(),gx()}function u8(){G()}function d8(){H(F._typeof),Y(F._import)?f8():s8(),!h2()&&Y(F.lessThan)&&l5()}function f8(){H(F._import),H(F.parenL),H(F.string),H(F.parenR),J(F.dot)&&s8(),Y(F.lessThan)&&l5()}function p8(){J(F._const);let e=J(F._in),t=f2(P._out);J(F._const),(e||t)&&!Y(F.name)?z.tokens[z.tokens.length-1].type=F.name:$(),J(F._extends)&&_x(),J(F.eq)&&_x()}function m8(){Y(F.lessThan)&&h8()}function h8(){let e=K(0);for(Y(F.lessThan)||Y(F.typeParameterStart)?G():U();!J(F.greaterThan)&&!z.error;)p8(),J(F.comma);q(e)}function g8(e){let t=e===F.arrow;m8(),H(F.parenL),z.scopeDepth++,Eb(F.parenR,!1),z.scopeDepth--,(t||Y(e))&&px(e)}function _8(){J(F.comma)||v2()}function v8(){g8(F.colon),_8()}function y8(){let e=z.snapshot();G();let t=J(F.name)&&Y(F.colon);return z.restoreFromSnapshot(e),t}function b8(){if(!(Y(F.bracketL)&&y8()))return!1;let e=K(0);return H(F.bracketL),$(),gx(),H(F.bracketR),mx(),_8(),q(e),!0}function x8(e){J(F.question),!e&&(Y(F.parenL)||Y(F.lessThan))?(g8(F.colon),_8()):(mx(),_8())}function S8(){if(Y(F.parenL)||Y(F.lessThan)){v8();return}if(Y(F._new)){G(),Y(F.parenL)||Y(F.lessThan)?v8():x8(!1);return}let e=!!o8([P._readonly]);b8()||((V(P._get)||V(P._set))&&i8(),m9(-1),x8(e))}function C8(){w8()}function w8(){for(H(F.braceL);!J(F.braceR)&&!z.error;)S8()}function T8(){let e=z.snapshot(),t=E8();return z.restoreFromSnapshot(e),t}function E8(){return G(),J(F.plus)||J(F.minus)?V(P._readonly):(V(P._readonly)&&G(),!Y(F.bracketL)||(G(),!r8())?!1:(G(),Y(F._in)))}function ex(){H(F.braceL),Y(F.plus)||Y(F.minus)?(G(),p2(P._readonly)):f2(P._readonly),H(F.bracketL),$(),H(F._in),_x(),f2(P._as)&&_x(),H(F.bracketR),Y(F.plus)||Y(F.minus)?(G(),H(F.question)):J(F.question),J(F.colon)&&_x(),v2(),H(F.braceR)}function tx(){for(H(F.bracketL);!J(F.bracketR)&&!z.error;)nx(),J(F.comma)}function nx(){J(F.ellipsis)?_x():(_x(),J(F.question)),J(F.colon)&&_x()}function rx(){H(F.parenL),_x(),H(F.parenR)}function ix(){for(c4(),c4();!Y(F.backQuote)&&!z.error;)H(F.dollarBraceL),_x(),c4(),c4();G()}var ax;{let e=ax||={};e[e.TSFunctionType=0]=`TSFunctionType`,e[e.TSConstructorType=1]=`TSConstructorType`,e[e.TSAbstractConstructorType=2]=`TSAbstractConstructorType`}function ox(e){e===ax.TSAbstractConstructorType&&p2(P._abstract),(e===ax.TSConstructorType||e===ax.TSAbstractConstructorType)&&H(F._new);let t=z.inDisallowConditionalTypesContext;z.inDisallowConditionalTypesContext=!1,g8(F.arrow),z.inDisallowConditionalTypesContext=t}function sx(){switch(z.type){case F.name:c8();return;case F._void:case F._null:G();return;case F.string:case F.num:case F.bigint:case F.decimal:case F._true:case F._false:r9();return;case F.minus:G(),r9();return;case F._this:u8(),V(P._is)&&!h2()&&l8();return;case F._typeof:d8();return;case F._import:f8();return;case F.braceL:T8()?ex():C8();return;case F.bracketL:tx();return;case F.parenL:rx();return;case F.backQuote:ix();return;default:if(z.type&F.IS_KEYWORD){G(),z.tokens[z.tokens.length-1].type=F.name;return}}U()}function cx(){if(p2(P._infer),$(),Y(F._extends)){let e=z.snapshot();H(F._extends);let t=z.inDisallowConditionalTypesContext;z.inDisallowConditionalTypesContext=!0,_x(),z.inDisallowConditionalTypesContext=t,(z.error||!z.inDisallowConditionalTypesContext&&Y(F.question))&&z.restoreFromSnapshot(e)}}function lx(){if(V(P._keyof)||V(P._unique)||V(P._readonly))G(),lx();else if(V(P._infer))cx();else{let e=z.inDisallowConditionalTypesContext;z.inDisallowConditionalTypesContext=!1,function(){for(sx();!h2()&&J(F.bracketL);)J(F.bracketR)||(_x(),H(F.bracketR))}(),z.inDisallowConditionalTypesContext=e}}function ux(){if(J(F.bitwiseAND),lx(),Y(F.bitwiseAND))for(;J(F.bitwiseAND);)lx()}function dx(){if(Y(F.name)||Y(F._this))return G(),!0;if(Y(F.braceL)||Y(F.bracketL)){let e=1;for(G();e>0&&!z.error;)Y(F.braceL)||Y(F.bracketL)?e++:(Y(F.braceR)||Y(F.bracketR))&&e--,G();return!0}return!1}function fx(){return G(),!!(Y(F.parenR)||Y(F.ellipsis)||dx()&&(Y(F.colon)||Y(F.comma)||Y(F.question)||Y(F.eq)||Y(F.parenR)&&(G(),Y(F.arrow))))}function px(e){let t=K(0);H(e),hx()||_x(),q(t)}function mx(){Y(F.colon)&&gx()}function hx(){let e=z.snapshot();return V(P._asserts)?(G(),f2(P._is)?(_x(),!0):r8()||Y(F._this)?(G(),f2(P._is)&&_x(),!0):(z.restoreFromSnapshot(e),!1)):r8()||Y(F._this)?(G(),V(P._is)&&!h2()?(G(),_x(),!0):(z.restoreFromSnapshot(e),!1)):!1}function gx(){let e=K(0);H(F.colon),_x(),q(e)}function _x(){if(vx(),z.inDisallowConditionalTypesContext||h2()||!J(F._extends))return;let e=z.inDisallowConditionalTypesContext;z.inDisallowConditionalTypesContext=!0,vx(),z.inDisallowConditionalTypesContext=e,H(F.question),_x(),H(F.colon),_x()}function vx(){Y(F.lessThan)||Y(F.parenL)&&function(){let e=z.snapshot(),t=fx();return z.restoreFromSnapshot(e),t}()?ox(ax.TSFunctionType):Y(F._new)?ox(ax.TSConstructorType):V(P._abstract)&&d4()===F._new?ox(ax.TSAbstractConstructorType):function(){if(J(F.bitwiseOR),ux(),Y(F.bitwiseOR))for(;J(F.bitwiseOR);)ux()}()}function yx(){if(J(F.jsxTagStart)){z.tokens[z.tokens.length-1].type=F.typeParameterStart;let e=K(1);for(;!Y(F.greaterThan)&&!z.error;)_x(),J(F.comma);l7(),q(e)}}function bx(){for(;!Y(F.braceL)&&!z.error;)xx(),J(F.comma)}function xx(){s8(),Y(F.lessThan)&&l5()}function Sx(){Sb(!1),m8(),J(F._extends)&&bx(),w8()}function Cx(){Sb(!1),m8(),H(F.eq),_x(),v2()}function wx(){if(Y(F.string)?r9():$(),J(F.eq)){let e=z.tokens.length-1;m7(),z.tokens[e].rhsEndIndex=z.tokens.length}}function Tx(){for(Sb(!1),H(F.braceL);!J(F.braceR)&&!z.error;)wx(),J(F.comma)}function Ex(){H(F.braceL),mw(F.braceR)}function e5(){Sb(!1),J(F.dot)?e5():Ex()}function t5(){V(P._global)?$():Y(F.string)?e9():U(),Y(F.braceL)?Ex():v2()}function n5(){Cb(),H(F.eq),V(P._require)&&d4()===F.parenL?(p2(P._require),H(F.parenL),Y(F.string)||U(),r9(),H(F.parenR)):s8(),v2()}function r5(){if(_2())return!1;switch(z.type){case F._function:{let e=K(1);return G(),yw(z.start,!0),q(e),!0}case F._class:{let e=K(1);return xw(!0,!1),q(e),!0}case F._const:if(Y(F._const)&&d2(P._enum)){let e=K(1);return H(F._const),p2(P._enum),z.tokens[z.tokens.length-1].type=F._enum,Tx(),q(e),!0}case F._var:case F._let:{let e=K(1);return uw(z.type!==F._var),q(e),!0}case F.name:{let e=K(1),t=z.contextualKeyword,n=!1;return t===P._global?(t5(),n=!0):n=o5(t,!0),q(e),n}default:return!1}}function i5(){return o5(z.contextualKeyword,!0)}function a5(e){switch(e){case P._declare:{let e=z.tokens.length-1;if(r5())return z.tokens[e].type=F._declare,!0;break}case P._global:if(Y(F.braceL))return Ex(),!0;break;default:return o5(e,!1)}return!1}function o5(e,t){switch(e){case P._abstract:if(s5(t)&&Y(F._class))return z.tokens[z.tokens.length-1].type=F._abstract,xw(!0,!1),!0;break;case P._enum:if(s5(t)&&Y(F.name))return z.tokens[z.tokens.length-1].type=F._enum,Tx(),!0;break;case P._interface:if(s5(t)&&Y(F.name)){let e=K(t?2:1);return Sx(),q(e),!0}break;case P._module:if(s5(t)){if(Y(F.string)){let e=K(t?2:1);return t5(),q(e),!0}if(Y(F.name)){let e=K(t?2:1);return e5(),q(e),!0}}break;case P._namespace:if(s5(t)&&Y(F.name)){let e=K(t?2:1);return e5(),q(e),!0}break;case P._type:if(s5(t)&&Y(F.name)){let e=K(t?2:1);return Cx(),q(e),!0}}return!1}function s5(e){return e?(G(),!0):!_2()}function c5(){z.type===F.bitShiftL&&(--z.pos,X(F.lessThan)),l5()}function l5(){let e=K(0);for(H(F.lessThan);!Y(F.greaterThan)&&!z.error;)_x(),J(F.comma);e?(H(F.greaterThan),q(e)):(q(e),n3(),H(F.greaterThan),z.tokens[z.tokens.length-1].isType=!0)}function u5(){if(Y(F.name))switch(z.contextualKeyword){case P._abstract:case P._declare:case P._enum:case P._interface:case P._module:case P._namespace:case P._type:return!0}return!1}function d5(e,t){if(Y(F.colon)&&px(F.colon),!Y(F.braceL)&&_2()){let t=z.tokens.length-1;for(;t>=0&&(z.tokens[t].start>=e||z.tokens[t].type===F._default||z.tokens[t].type===F._export);)z.tokens[t].isType=!0,t--}else v9(!1,t)}function f5(e,t,n){if(!h2()&&J(F.bang))z.tokens[z.tokens.length-1].type=F.nonNullAssertion;else{if(Y(F.lessThan)||Y(F.bitShiftL)){let n=z.snapshot();if(!t&&w7()&&function(){let e=z.snapshot();return h8(),bw(),Y(F.colon)&&px(F.colon),H(F.arrow),z.error?(z.restoreFromSnapshot(e),!1):(v9(!0),!0)}())return;if(c5(),!t&&J(F.parenL)?(z.tokens[z.tokens.length-1].subscriptStartIndex=e,T7()):Y(F.backQuote)?l9():(z.type===F.greaterThan||z.type!==F.parenL&&z.type&F.IS_EXPRESSION_START&&!h2())&&U(),z.error)z.restoreFromSnapshot(n);else return}else!t&&Y(F.questionDot)&&d4()===F.lessThan&&(G(),z.tokens[e].isOptionalChainStart=!0,z.tokens[z.tokens.length-1].subscriptStartIndex=e,l5(),H(F.parenL),T7());C7(e,t,n)}}function p5(){if(J(F._import))return V(P._type)&&d4()!==F.eq&&p2(P._type),n5(),!0;if(J(F.eq))return p7(),v2(),!0;if(f2(P._as))return p2(P._namespace),$(),v2(),!0;if(V(P._type)){let e=d4();(e===F.braceL||e===F.star)&&G()}return!1}function m5(){$(),Y(F.comma)||Y(F.braceR)?z.tokens[z.tokens.length-1].identifierRole=W.ImportDeclaration:($(),Y(F.comma)||Y(F.braceR)?(z.tokens[z.tokens.length-1].identifierRole=W.ImportDeclaration,z.tokens[z.tokens.length-2].isType=!0,z.tokens[z.tokens.length-1].isType=!0):($(),Y(F.comma)||Y(F.braceR)?(z.tokens[z.tokens.length-3].identifierRole=W.ImportAccess,z.tokens[z.tokens.length-1].identifierRole=W.ImportDeclaration):($(),z.tokens[z.tokens.length-3].identifierRole=W.ImportAccess,z.tokens[z.tokens.length-1].identifierRole=W.ImportDeclaration,z.tokens[z.tokens.length-4].isType=!0,z.tokens[z.tokens.length-3].isType=!0,z.tokens[z.tokens.length-2].isType=!0,z.tokens[z.tokens.length-1].isType=!0)))}function h5(){$(),Y(F.comma)||Y(F.braceR)?z.tokens[z.tokens.length-1].identifierRole=W.ExportAccess:($(),Y(F.comma)||Y(F.braceR)?(z.tokens[z.tokens.length-1].identifierRole=W.ExportAccess,z.tokens[z.tokens.length-2].isType=!0,z.tokens[z.tokens.length-1].isType=!0):($(),Y(F.comma)||Y(F.braceR)?z.tokens[z.tokens.length-3].identifierRole=W.ExportAccess:($(),z.tokens[z.tokens.length-3].identifierRole=W.ExportAccess,z.tokens[z.tokens.length-4].isType=!0,z.tokens[z.tokens.length-3].isType=!0,z.tokens[z.tokens.length-2].isType=!0,z.tokens[z.tokens.length-1].isType=!0)))}function g5(){if(V(P._abstract)&&d4()===F._class)return z.type=F._abstract,G(),xw(!0,!0),!0;if(V(P._interface)){let e=K(2);return o5(P._interface,!0),q(e),!0}return!1}function _5(){if(z.type===F._const){let e=p4();if(e.type===F.name&&e.contextualKeyword===P._enum)return H(F._const),p2(P._enum),z.tokens[z.tokens.length-1].type=F._enum,Tx(),!0}return!1}function v5(e){let t=z.tokens.length;a8([P._abstract,P._readonly,P._declare,P._static,P._override]);let n=z.tokens.length;if(b8()){let r=e?t-1:t;for(let e=r;e<n;e++)z.tokens[e].isType=!0;return!0}return!1}function y5(){let e=f2(P._declare);e&&(z.tokens[z.tokens.length-1].type=F._declare);let t=!1;if(Y(F.name)){if(e){let e=K(2);t=i5(),q(e)}else t=i5()}if(!t){if(e){let e=K(2);xC(!0),q(e)}else xC(!0)}}function b5(e){if(e&&(Y(F.lessThan)||Y(F.bitShiftL))&&c5(),f2(P._implements)){z.tokens[z.tokens.length-1].type=F._implements;let e=K(1);bx(),q(e)}}function x5(e,t){if(!Y(F.lessThan))return h7(e,t);let n=z.snapshot(),r=h7(e,t);if(z.error)z.restoreFromSnapshot(n);else return r;return z.type=F.typeParameterStart,h8(),(r=h7(e,t))||U(),r}function S5(e,t){if(!Y(F.lessThan))return h7(e,t);let n=z.snapshot();h8();let r=h7(e,t);if(r||U(),z.error)z.restoreFromSnapshot(n);else return r;return h7(e,t)}function C5(){if(Y(F.colon)){let e=z.snapshot();px(F.colon),m2()&&U(),Y(F.arrow)||U(),z.error&&z.restoreFromSnapshot(e)}return J(F.arrow)}function w5(){let e=!1,t=!1;for(;;){if(z.pos>=B.length){U(`Unterminated JSX contents`);return}let n=B.charCodeAt(z.pos);if(n===I.lessThan||n===I.leftCurlyBrace){if(z.pos===z.start){if(n===I.lessThan){z.pos++,X(F.jsxTagStart);return}a3(n);return}X(e&&!t?F.jsxEmptyText:F.jsxText);return}n===I.lineFeed?e=!0:n!==I.space&&n!==I.carriageReturn&&n!==I.tab&&(t=!0),z.pos++}}function T5(e){for(z.pos++;;){if(z.pos>=B.length){U(`Unterminated string constant`);return}if(B.charCodeAt(z.pos)===e){z.pos++;break}z.pos++}X(F.string)}function E5(){let e;do{if(z.pos>B.length){U(`Unexpectedly reached the end of input.`);return}e=B.charCodeAt(++z.pos)}while(C2[e]||e===I.dash);X(F.jsxName)}function e7(){l7()}function t7(e){e7(),J(F.colon)?e7():z.tokens[z.tokens.length-1].identifierRole=e}function n7(){let e=z.tokens.length;t7(W.Access);let t=!1;for(;Y(F.dot);)t=!0,l7(),e7();if(!t){let t=z.tokens[e],n=B.charCodeAt(t.start);n>=I.lowercaseA&&n<=I.lowercaseZ&&(t.identifierRole=null)}}function r7(){switch(z.type){case F.braceL:G(),p7(),l7();return;case F.jsxTagStart:c7(),l7();return;case F.string:l7();return;default:U(`JSX value should be either an expression or a quoted JSX text`)}}function i7(){H(F.ellipsis),p7()}function a7(e){if(Y(F.jsxTagEnd))return!1;n7(),L&&yx();let t=!1;for(;!Y(F.slash)&&!Y(F.jsxTagEnd)&&!z.error;)J(F.braceL)?(t=!0,H(F.ellipsis),m7(),l7()):(t&&z.end-z.start===3&&B.charCodeAt(z.start)===I.lowercaseK&&B.charCodeAt(z.start+1)===I.lowercaseE&&B.charCodeAt(z.start+2)===I.lowercaseY&&(z.tokens[e].jsxRole=e4.KeyAfterPropSpread),t7(W.ObjectKey),Y(F.eq)&&(l7(),r7()));let n=Y(F.slash);return n&&l7(),n}function o7(){Y(F.jsxTagEnd)||n7()}function s7(){let e=z.tokens.length-1;z.tokens[e].jsxRole=e4.NoChildren;let t=0;if(!a7(e))for(u7();;)switch(z.type){case F.jsxTagStart:if(l7(),Y(F.slash)){l7(),o7(),z.tokens[e].jsxRole!==e4.KeyAfterPropSpread&&(t===1?z.tokens[e].jsxRole=e4.OneChild:t>1&&(z.tokens[e].jsxRole=e4.StaticChildren));return}t++,s7(),u7();break;case F.jsxText:t++,u7();break;case F.jsxEmptyText:u7();break;case F.braceL:G(),Y(F.ellipsis)?(i7(),u7(),t+=2):(Y(F.braceR)||(t++,p7()),u7());break;default:U();return}}function c7(){l7(),s7()}function l7(){z.tokens.push(new s4),b4(),z.start=z.pos;let e=B.charCodeAt(z.pos);if(w2[e])E5();else if(e===I.quotationMark||e===I.apostrophe)T5(e);else switch(++z.pos,e){case I.greaterThan:X(F.jsxTagEnd);break;case I.lessThan:X(F.jsxTagStart);break;case I.slash:X(F.slash);break;case I.equalsTo:X(F.eq);break;case I.leftCurlyBrace:X(F.braceL);break;case I.dot:X(F.dot);break;case I.colon:X(F.colon);break;default:U()}}function u7(){z.tokens.push(new s4),z.start=z.pos,w5()}function d7(e){if(Y(F.question)){let e=d4();if(e===F.colon||e===F.comma||e===F.parenR)return}g7(e)}var f7=class{constructor(e){this.stop=e}};function p7(e=!1){if(m7(e),Y(F.comma))for(;J(F.comma);)m7(e)}function m7(e=!1,t=!1){return L?function(e,t){return i2?x5(e,t):S5(e,t)}(e,t):R?gC(e,t):h7(e,t)}function h7(e,t){if(Y(F._yield))return G(),!Y(F.semi)&&!m2()&&(J(F.star),m7()),!1;(Y(F.parenL)||Y(F.name)||Y(F._yield))&&(z.potentialArrowAt=z.start);let n=function(e){let t=z.tokens.length;return v7()?!0:(_7(t,-1,e),!1)}(e)?!0:(function(e){L||R?d7(e):g7(e)}(e),!1);return t&&s9(),z.type&F.IS_ASSIGN?(G(),m7(e),!1):n}function g7(e){J(F.question)&&(m7(),H(F.colon),m7(e))}function _7(e,t,n){if(L&&(F._in&F.PRECEDENCE_MASK)>t&&!h2()&&(f2(P._as)||f2(P._satisfies))){let r=K(1);_x(),q(r),n3(),_7(e,t,n);return}let r=z.type&F.PRECEDENCE_MASK;if(r>0&&(!n||!Y(F._in))&&r>t){let i=z.type;G(),i===F.nullishCoalescing&&(z.tokens[z.tokens.length-1].nullishStartIndex=e);let a=z.tokens.length;v7(),_7(a,i&F.IS_RIGHT_ASSOCIATIVE?r-1:r,n),i===F.nullishCoalescing&&(z.tokens[e].numNullishCoalesceStarts++,z.tokens[z.tokens.length-1].numNullishCoalesceEnds++),_7(e,t,n)}}function v7(){if(L&&!i2&&J(F.lessThan))return function(){let e=K(1);_x(),H(F.greaterThan),q(e),v7()}(),!1;if(V(P._module)&&g4()===I.leftCurlyBrace&&!g2())return p2(P._module),H(F.braceL),mw(F.braceR),!1;if(z.type&F.IS_PREFIX)return G(),v7(),!1;if(y7())return!0;for(;z.type&F.IS_POSTFIX&&!m2();)z.type===F.preIncDec&&(z.type=F.postIncDec),G();return!1}function y7(){let e=z.tokens.length;return e9()?!0:(b7(e),z.tokens.length>e&&z.tokens[e].isOptionalChainStart&&(z.tokens[z.tokens.length-1].isOptionalChainEnd=!0),!1)}function b7(e,t=!1){R?vC(e,t):x7(e,t)}function x7(e,t=!1){let n=new f7(!1);do S7(e,t,n);while(!n.stop&&!z.error)}function S7(e,t,n){L?f5(e,t,n):R?aC(e,t,n):C7(e,t,n)}function C7(e,t,n){if(!t&&J(F.doubleColon))E7(),n.stop=!0,b7(e,t);else if(Y(F.questionDot)){if(z.tokens[e].isOptionalChainStart=!0,t&&d4()===F.parenL){n.stop=!0;return}G(),z.tokens[z.tokens.length-1].subscriptStartIndex=e,J(F.bracketL)?(p7(),H(F.bracketR)):J(F.parenL)?T7():t9()}else if(J(F.dot))z.tokens[z.tokens.length-1].subscriptStartIndex=e,t9();else if(J(F.bracketL))z.tokens[z.tokens.length-1].subscriptStartIndex=e,p7(),H(F.bracketR);else if(!t&&Y(F.parenL)){if(w7()){let t=z.snapshot(),r=z.tokens.length;G(),z.tokens[z.tokens.length-1].subscriptStartIndex=e;let i=o2();z.tokens[z.tokens.length-1].contextId=i,T7(),z.tokens[z.tokens.length-1].contextId=i,(Y(F.colon)||Y(F.arrow))&&(z.restoreFromSnapshot(t),n.stop=!0,z.scopeDepth++,bw(),function(e){L?Y(F.colon)&&gx():R&&hC(),H(F.arrow),g9(e)}(r))}else{G(),z.tokens[z.tokens.length-1].subscriptStartIndex=e;let t=o2();z.tokens[z.tokens.length-1].contextId=t,T7(),z.tokens[z.tokens.length-1].contextId=t}}else Y(F.backQuote)?l9():n.stop=!0}function w7(){return z.tokens[z.tokens.length-1].contextualKeyword===P._async&&!m2()}function T7(){let e=!0;for(;!J(F.parenR)&&!z.error;){if(e)e=!1;else if(H(F.comma),J(F.parenR))break;b9(!1)}}function E7(){let e=z.tokens.length;e9(),b7(e,!0)}function e9(){if(J(F.modulo))return $(),!1;if(Y(F.jsxText)||Y(F.jsxEmptyText))return r9(),!1;if(Y(F.lessThan)&&i2)return z.type=F.jsxTagStart,c7(),G(),!1;let e=z.potentialArrowAt===z.start;switch(z.type){case F.slash:case F.assign:l4();case F._super:case F._this:case F.regexp:case F.num:case F.bigint:case F.decimal:case F.string:case F._null:case F._true:case F._false:return G(),!1;case F._import:return G(),Y(F.dot)&&(z.tokens[z.tokens.length-1].type=F.name,G(),$()),!1;case F.name:{let t=z.tokens.length,n=z.start,r=z.contextualKeyword;return $(),r===P._await?(x9(),!1):r===P._async&&Y(F._function)&&!m2()?(G(),yw(n,!1),!1):e&&r===P._async&&!m2()&&Y(F.name)?(z.scopeDepth++,Sb(!1),H(F.arrow),g9(t),!0):Y(F._do)&&!m2()?(G(),pw(),!1):e&&!m2()&&Y(F.arrow)?(z.scopeDepth++,wb(!1),H(F.arrow),g9(t),!0):(z.tokens[z.tokens.length-1].identifierRole=W.Access,!1)}case F._do:return G(),pw(),!1;case F.parenL:return a9(e);case F.bracketL:return G(),y9(F.bracketR,!0),!1;case F.braceL:return u9(!1,!1),!1;case F._function:return n9(),!1;case F.at:wC();case F._class:return xw(!1),!1;case F._new:return c9(),!1;case F.backQuote:return l9(),!1;case F.doubleColon:return G(),E7(),!1;case F.hash:{let e=g4();return w2[e]||e===I.backslash?t9():G(),!1}default:return U(),!1}}function t9(){J(F.hash),$()}function n9(){let e=z.start;$(),J(F.dot)&&$(),yw(e,!1)}function r9(){G()}function i9(){H(F.parenL),p7(),H(F.parenR)}function a9(e){let t=z.snapshot(),n=z.tokens.length;H(F.parenL);let r=!0;for(;!Y(F.parenR)&&!z.error;){if(r)r=!1;else if(H(F.comma),Y(F.parenR))break;if(Y(F.ellipsis)){xb(!1),s9();break}m7(!1,!0)}return H(F.parenR),e&&(Y(F.colon)||!m2())&&o9()?(z.restoreFromSnapshot(t),z.scopeDepth++,bw(),o9(),g9(n),!z.error||(z.restoreFromSnapshot(t),a9(!1),!1)):!1}function o9(){return L?C5():R?_C():J(F.arrow)}function s9(){(L||R)&&(u4(F.question),Y(F.colon)&&(L?gx():R&&nC()))}function c9(){H(F._new),J(F.dot)?$():(E7(),J(F.questionDot),R&&oC(),J(F.parenL)&&y9(F.parenR))}function l9(){for(c4(),c4();!Y(F.backQuote)&&!z.error;)H(F.dollarBraceL),p7(),c4(),c4();G()}function u9(e,t){let n=o2(),r=!0;for(G(),z.tokens[z.tokens.length-1].contextId=n;!J(F.braceR)&&!z.error;){if(r)r=!1;else if(H(F.comma),J(F.braceR))break;let i=!1;if(Y(F.ellipsis)){let n=z.tokens.length;if(bb(),e&&(z.tokens.length===n+2&&wb(t),J(F.braceR)))break}else e||(i=J(F.star)),!e&&V(P._async)?(i&&U(),$(),Y(F.colon)||Y(F.parenL)||Y(F.braceR)||Y(F.eq)||Y(F.comma)||(Y(F.star)&&(G(),i=!0),m9(n))):m9(n),p9(e,t,n)}z.tokens[z.tokens.length-1].contextId=n}function d9(e,t){let n=z.start;return Y(F.parenL)?(e&&U(),h9(n,!1),!0):!e&&(Y(F.string)||Y(F.num)||Y(F.bracketL)||Y(F.name)||z.type&F.IS_KEYWORD)?(m9(t),h9(n,!1),!0):!1}function f9(e,t){if(J(F.colon)){e?n8(t):m7(!1);return}let n;n=e?z.scopeDepth===0?W.ObjectShorthandTopLevelDeclaration:t?W.ObjectShorthandBlockScopedDeclaration:W.ObjectShorthandFunctionScopedDeclaration:W.ObjectShorthand,z.tokens[z.tokens.length-1].identifierRole=n,n8(t,!0)}function p9(e,t,n){L?m8():R&&Y(F.lessThan)&&(sS(),Y(F.parenL)||U()),d9(e,n)||f9(e,t)}function m9(e){R&&iC(),J(F.bracketL)?(z.tokens[z.tokens.length-1].contextId=e,m7(),H(F.bracketR),z.tokens[z.tokens.length-1].contextId=e):(Y(F.num)||Y(F.string)||Y(F.bigint)||Y(F.decimal)?e9():t9(),z.tokens[z.tokens.length-1].identifierRole=W.ObjectKey,z.tokens[z.tokens.length-1].contextId=e)}function h9(e,t){let n=o2();z.scopeDepth++;let r=z.tokens.length;bw(t,n),_9(e,n);let i=z.tokens.length;z.scopes.push(new t2(r,i,!0)),z.scopeDepth--}function g9(e){v9(!0);let t=z.tokens.length;z.scopes.push(new t2(e,t,!0)),z.scopeDepth--}function _9(e,t=0){L?d5(e,t):R?function(e){Y(F.colon)&&w9(),v9(!1,e)}(t):v9(!1,t)}function v9(e,t=0){e&&!Y(F.braceL)?m7():pw(!0,t)}function y9(e,t=!1){let n=!0;for(;!J(e)&&!z.error;){if(n)n=!1;else if(H(F.comma),J(e))break;b9(t)}}function b9(e){e&&Y(F.comma)||(Y(F.ellipsis)?(bb(),s9()):Y(F.question)?G():m7(!1,!0))}function $(){G(),z.tokens[z.tokens.length-1].type=F.name}function x9(){v7()}function S9(e){let t=K(0);H(e||F.colon),tC(),q(t)}function C9(){H(F.modulo),p2(P._checks),J(F.parenL)&&(p7(),H(F.parenR))}function w9(){let e=K(0);H(F.colon),Y(F.modulo)?C9():(tC(),Y(F.modulo)&&C9()),q(e)}function T9(){Y(F._class)?(G(),eS(!0)):Y(F._function)?(G(),$(),Y(F.lessThan)&&sS(),H(F.parenL),CS(),H(F.parenR),w9(),v2()):Y(F._var)?(G(),rC(),v2()):f2(P._module)?J(F.dot)?(p2(P._exports),nC(),v2()):function(){for(Y(F.string)?e9():$(),H(F.braceL);!Y(F.braceR)&&!z.error;)Y(F._import)?(G(),mT()):U();H(F.braceR)}():V(P._type)?(G(),iS()):V(P._opaque)?(G(),aS(!0)):V(P._interface)?(G(),eS()):Y(F._export)?E9():U()}function E9(){H(F._export),J(F._default)?Y(F._function)||Y(F._class)?T9():(tC(),v2()):Y(F._var)||Y(F._function)||Y(F._class)||V(P._opaque)?T9():Y(F.star)||Y(F.braceL)||V(P._interface)||V(P._type)||V(P._opaque)?iT():U()}function eS(e=!1){if(rS(),Y(F.lessThan)&&sS(),J(F._extends))do tS();while(!e&&J(F.comma));if(V(P._mixins)){G();do tS();while(J(F.comma))}if(V(P._implements)){G();do tS();while(J(F.comma))}hS(e,!1,e)}function tS(){vS(!1),Y(F.lessThan)&&cS()}function nS(){eS()}function rS(){$()}function iS(){rS(),Y(F.lessThan)&&sS(),S9(F.eq),v2()}function aS(e){p2(P._type),rS(),Y(F.lessThan)&&sS(),Y(F.colon)&&S9(F.colon),e||S9(F.eq),v2()}function oS(){iC(),rC(),J(F.eq)&&tC()}function sS(){let e=K(0);Y(F.lessThan)||Y(F.typeParameterStart)?G():U();do oS(),Y(F.greaterThan)||H(F.comma);while(!Y(F.greaterThan)&&!z.error);H(F.greaterThan),q(e)}function cS(){let e=K(0);for(H(F.lessThan);!Y(F.greaterThan)&&!z.error;)tC(),Y(F.greaterThan)||H(F.comma);H(F.greaterThan),q(e)}function lS(){if(p2(P._interface),J(F._extends))do tS();while(J(F.comma));hS(!1,!1,!1)}function uS(){Y(F.num)||Y(F.string)?e9():$()}function dS(){d4()===F.colon?(uS(),S9()):tC(),H(F.bracketR),S9()}function fS(){uS(),H(F.bracketR),H(F.bracketR),Y(F.lessThan)||Y(F.parenL)?pS():(J(F.question),S9())}function pS(){for(Y(F.lessThan)&&sS(),H(F.parenL);!Y(F.parenR)&&!Y(F.ellipsis)&&!z.error;)SS(),Y(F.parenR)||H(F.comma);J(F.ellipsis)&&SS(),H(F.parenR),S9()}function mS(){pS()}function hS(e,t,n){let r;for(t&&Y(F.braceBarL)?(H(F.braceBarL),r=F.braceBarR):(H(F.braceL),r=F.braceR);!Y(r)&&!z.error;){if(n&&V(P._proto)){let t=d4();t!==F.colon&&t!==F.question&&(G(),e=!1)}if(e&&V(P._static)){let e=d4();e!==F.colon&&e!==F.question&&G()}if(iC(),J(F.bracketL))J(F.bracketL)?fS():dS();else if(Y(F.parenL)||Y(F.lessThan))mS();else{if(V(P._get)||V(P._set)){let e=d4();(e===F.name||e===F.string||e===F.num)&&G()}gS()}_S()}H(r)}function gS(){if(Y(F.ellipsis)){if(H(F.ellipsis),J(F.comma)||J(F.semi),Y(F.braceR))return;tC()}else uS(),Y(F.lessThan)||Y(F.parenL)?pS():(J(F.question),S9())}function _S(){J(F.semi)||J(F.comma)||Y(F.braceR)||Y(F.braceBarR)||U()}function vS(e){for(e||$();J(F.dot);)$()}function yS(){vS(!0),Y(F.lessThan)&&cS()}function bS(){H(F._typeof),wS()}function xS(){for(H(F.bracketL);z.pos<B.length&&!Y(F.bracketR)&&(tC(),!Y(F.bracketR));)H(F.comma);H(F.bracketR)}function SS(){let e=d4();e===F.colon||e===F.question?($(),J(F.question),S9()):tC()}function CS(){for(;!Y(F.parenR)&&!Y(F.ellipsis)&&!z.error;)SS(),Y(F.parenR)||H(F.comma);J(F.ellipsis)&&SS()}function wS(){let e=!1,t=z.noAnonFunctionType;switch(z.type){case F.name:if(V(P._interface)){lS();return}$(),yS();return;case F.braceL:hS(!1,!1,!1);return;case F.braceBarL:hS(!1,!0,!1);return;case F.bracketL:xS();return;case F.lessThan:sS(),H(F.parenL),CS(),H(F.parenR),H(F.arrow),tC();return;case F.parenL:if(G(),!Y(F.parenR)&&!Y(F.ellipsis)){if(Y(F.name)){let t=d4();e=t!==F.question&&t!==F.colon}else e=!0}if(e){if(z.noAnonFunctionType=!1,tC(),z.noAnonFunctionType=t,z.noAnonFunctionType||!(Y(F.comma)||Y(F.parenR)&&d4()===F.arrow)){H(F.parenR);return}J(F.comma)}CS(),H(F.parenR),H(F.arrow),tC();return;case F.minus:G(),r9();return;case F.string:case F.num:case F._true:case F._false:case F._null:case F._this:case F._void:case F.star:G();return;default:if(z.type===F._typeof){bS();return}if(z.type&F.IS_KEYWORD){G(),z.tokens[z.tokens.length-1].type=F.name;return}}U()}function TS(){J(F.question)?TS():function(){for(wS();!m2()&&(Y(F.bracketL)||Y(F.questionDot));)J(F.questionDot),H(F.bracketL),J(F.bracketR)||(tC(),H(F.bracketR))}()}function ES(){TS(),!z.noAnonFunctionType&&J(F.arrow)&&tC()}function eC(){for(J(F.bitwiseAND),ES();J(F.bitwiseAND);)ES()}function tC(){for(J(F.bitwiseOR),eC();J(F.bitwiseOR);)eC()}function nC(){S9()}function rC(){$(),Y(F.colon)&&nC()}function iC(){(Y(F.plus)||Y(F.minus))&&(G(),z.tokens[z.tokens.length-1].isType=!0)}function aC(e,t,n){if(Y(F.questionDot)&&d4()===F.lessThan){if(t){n.stop=!0;return}G(),cS(),H(F.parenL),T7()}else{if(!t&&Y(F.lessThan)){let e=z.snapshot();if(cS(),H(F.parenL),T7(),z.error)z.restoreFromSnapshot(e);else return}C7(e,t,n)}}function oC(){if(Y(F.lessThan)){let e=z.snapshot();cS(),z.error&&z.restoreFromSnapshot(e)}}function sC(){if(Y(F.name)&&z.contextualKeyword===P._interface){let e=K(0);return G(),nS(),q(e),!0}return V(P._enum)?(yC(),!0):!1}function cC(e){if(e===P._declare){if(Y(F._class)||Y(F.name)||Y(F._function)||Y(F._var)||Y(F._export)){let e=K(1);T9(),q(e)}}else if(Y(F.name)){if(e===P._interface){let e=K(1);nS(),q(e)}else if(e===P._type){let e=K(1);iS(),q(e)}else if(e===P._opaque){let e=K(1);aS(!1),q(e)}}v2()}function lC(){if(V(P._type)){let e=K(1);G(),Y(F.braceL)?(dT(),cT()):iS(),q(e)}else if(V(P._opaque)){let e=K(1);G(),aS(!1),q(e)}else if(V(P._interface)){let e=K(1);G(),nS(),q(e)}else xC(!0)}function uC(){if(f2(P._type)){let e=K(2);lT(),q(e)}else lT()}function dC(e){if(e&&Y(F.lessThan)&&cS(),V(P._implements)){let e=K(0);G(),z.tokens[z.tokens.length-1].type=F._implements;do rS(),Y(F.lessThan)&&cS();while(J(F.comma));q(e)}}function fC(){if(Y(F._typeof)||V(P._type)){let e=p4();(function(e){return(e.type===F.name||!!(e.type&F.IS_KEYWORD))&&e.contextualKeyword!==P._from}(e)||e.type===F.braceL||e.type===F.star)&&G()}}function pC(){let e=z.contextualKeyword===P._type||z.type===F._typeof;e?G():$(),V(P._as)&&!d2(P._as)?($(),e&&!Y(F.name)&&!(z.type&F.IS_KEYWORD)||$()):(e&&(Y(F.name)||z.type&F.IS_KEYWORD)&&$(),f2(P._as)&&$())}function mC(){if(Y(F.lessThan)){let e=K(0);sS(),q(e)}}function hC(){if(Y(F.colon)){let e=z.noAnonFunctionType;z.noAnonFunctionType=!0,nC(),z.noAnonFunctionType=e}}function gC(e,t){if(Y(F.lessThan)){let n=z.snapshot(),r=h7(e,t);if(z.error)z.restoreFromSnapshot(n),z.type=F.typeParameterStart;else return r;let i=K(0);if(sS(),q(i),r=h7(e,t))return!0;U()}return h7(e,t)}function _C(){if(Y(F.colon)){let e=K(0),t=z.snapshot(),n=z.noAnonFunctionType;z.noAnonFunctionType=!0,w9(),z.noAnonFunctionType=n,m2()&&U(),Y(F.arrow)||U(),z.error&&z.restoreFromSnapshot(t),q(e)}return J(F.arrow)}function vC(e,t=!1){if(z.tokens[z.tokens.length-1].contextualKeyword===P._async&&Y(F.lessThan)){let e=z.snapshot();if(function(){z.scopeDepth++;let e=z.tokens.length;return bw(),o9()?(g9(e),!0):!1}()&&!z.error)return;z.restoreFromSnapshot(e)}x7(e,t)}function yC(){p2(P._enum),z.tokens[z.tokens.length-1].type=F._enum,$(),f2(P._of)&&G(),H(F.braceL),function(){for(;!Y(F.braceR)&&!z.error&&!J(F.ellipsis);)bC(),Y(F.braceR)||H(F.comma)}(),H(F.braceR)}function bC(){$(),J(F.eq)&&G()}function xC(e){R&&sC()||(Y(F.at)&&wC(),SC(e))}function SC(e){if(L&&_5())return;let t=z.type;switch(t){case F._break:case F._continue:EC();return;case F._debugger:ew();return;case F._do:tw();return;case F._for:nw();return;case F._function:if(d4()===F.dot)break;e||U(),iw();return;case F._class:e||U(),xw(!0);return;case F._if:aw();return;case F._return:ow();return;case F._switch:sw();return;case F._throw:cw();return;case F._try:lw();return;case F._let:case F._const:e||U();case F._var:uw(t!==F._var);return;case F._while:dw();return;case F.braceL:pw();return;case F.semi:fw();return;case F._export:case F._import:{let e=d4();if(e===F.parenL||e===F.dot)break;G(),t===F._import?mT():iT();return}case F.name:if(z.contextualKeyword===P._async){let e=z.start,t=z.snapshot();if(G(),Y(F._function)&&!m2()){H(F._function),yw(e,!0);return}z.restoreFromSnapshot(t)}else if(z.contextualKeyword===P._using&&!g2()&&d4()===F.name){uw(!0);return}else if(CC()){p2(P._await),uw(!0);return}}let n=z.tokens.length;p7();let r=null;if(z.tokens.length===n+1){let e=z.tokens[z.tokens.length-1];e.type===F.name&&(r=e.contextualKeyword)}r==null?v2():J(F.colon)?xC(!0):function(e){L?function(e){a5(e)||v2()}(e):R?cC(e):v2()}(r)}function CC(){if(!V(P._await))return!1;let e=z.snapshot();return G(),!V(P._using)||h2()||(G(),!Y(F.name)||h2())?(z.restoreFromSnapshot(e),!1):(z.restoreFromSnapshot(e),!0)}function wC(){for(;Y(F.at);)TC()}function TC(){if(G(),J(F.parenL))p7(),H(F.parenR);else{for($();J(F.dot);)$();L&&(Y(F.lessThan)||Y(F.bitShiftL))&&c5(),J(F.parenL)&&T7()}}function EC(){G(),_2()||($(),v2())}function ew(){G(),v2()}function tw(){G(),xC(!1),H(F._while),i9(),J(F.semi)}function nw(){z.scopeDepth++;let e=z.tokens.length;rw();let t=z.tokens.length;z.scopes.push(new t2(e,t,!1)),z.scopeDepth--}function rw(){G();let e=!1;if(V(P._await)&&(e=!0,G()),H(F.parenL),Y(F.semi)){e&&U(),hw();return}let t=CC();if(t||Y(F._var)||Y(F._let)||Y(F._const)||V(P._using)&&!d2(P._of)){if(t&&p2(P._await),G(),_w(!0,z.type!==F._var),Y(F._in)||V(P._of)){gw(e);return}hw()}else p7(!0),Y(F._in)||V(P._of)?gw(e):(e&&U(),hw())}function iw(){let e=z.start;G(),yw(e,!0)}function aw(){G(),i9(),xC(!1),J(F._else)&&xC(!1)}function ow(){G(),_2()||(p7(),v2())}function sw(){G(),i9(),z.scopeDepth++;let e=z.tokens.length;for(H(F.braceL);!Y(F.braceR)&&!z.error;)if(Y(F._case)||Y(F._default)){let e=Y(F._case);G(),e&&p7(),H(F.colon)}else xC(!0);G();let t=z.tokens.length;z.scopes.push(new t2(e,t,!1)),z.scopeDepth--}function cw(){G(),p7(),v2()}function lw(){if(G(),pw(),Y(F._catch)){G();let e=null;if(Y(F.parenL)&&(z.scopeDepth++,e=z.tokens.length,H(F.parenL),Tb(!0),L&&mx(),H(F.parenR)),pw(),e!=null){let t=z.tokens.length;z.scopes.push(new t2(e,t,!1)),z.scopeDepth--}}J(F._finally)&&pw()}function uw(e){G(),_w(!1,e),v2()}function dw(){G(),i9(),xC(!1)}function fw(){G()}function pw(e=!1,t=0){let n=z.tokens.length;z.scopeDepth++,H(F.braceL),t&&(z.tokens[z.tokens.length-1].contextId=t),mw(F.braceR),t&&(z.tokens[z.tokens.length-1].contextId=t);let r=z.tokens.length;z.scopes.push(new t2(n,r,e)),z.scopeDepth--}function mw(e){for(;!J(e)&&!z.error;)xC(!0)}function hw(){H(F.semi),Y(F.semi)||p7(),H(F.semi),Y(F.parenR)||p7(),H(F.parenR),xC(!1)}function gw(e){e?f2(P._of):G(),p7(),H(F.parenR),xC(!1)}function _w(e,t){for(;;){if(vw(t),J(F.eq)){let t=z.tokens.length-1;m7(e),z.tokens[t].rhsEndIndex=z.tokens.length}if(!J(F.comma))break}}function vw(e){Tb(e),L?function(){let e=K(0);h2()||J(F.bang),mx(),q(e)}():R&&Y(F.colon)&&nC()}function yw(e,t,n=!1){Y(F.star)&&G(),t&&!n&&!Y(F.name)&&!Y(F._yield)&&U();let r=null;Y(F.name)&&(t||(r=z.tokens.length,z.scopeDepth++),Sb(!1));let i=z.tokens.length;z.scopeDepth++,bw(),_9(e);let a=z.tokens.length;z.scopes.push(new t2(i,a,!0)),z.scopeDepth--,r!==null&&(z.scopes.push(new t2(r,a,!0)),z.scopeDepth--)}function bw(e=!1,t=0){L?m8():R&&mC(),H(F.parenL),t&&(z.tokens[z.tokens.length-1].contextId=t),Eb(F.parenR,!1,!1,e,t),t&&(z.tokens[z.tokens.length-1].contextId=t)}function xw(e,t=!1){let n=o2();G(),z.tokens[z.tokens.length-1].contextId=n,z.tokens[z.tokens.length-1].isExpression=!e;let r=null;e||(r=z.tokens.length,z.scopeDepth++),rT(e,t),function(){let e=!1;J(F._extends)?(y7(),e=!0):e=!1,L?b5(e):R&&dC(e)}();let i=z.tokens.length;if(function(e){for(H(F.braceL);!J(F.braceR)&&!z.error;)J(F.semi)||(Y(F.at)?TC():ww(z.start,e))}(n),!z.error&&(z.tokens[i].contextId=n,z.tokens[z.tokens.length-1].contextId=n,r!==null)){let e=z.tokens.length;z.scopes.push(new t2(r,e,!1)),z.scopeDepth--}}function Sw(){return Y(F.eq)||Y(F.semi)||Y(F.braceR)||Y(F.bang)||Y(F.colon)}function Cw(){return Y(F.parenL)||Y(F.lessThan)}function ww(e,t){L&&a8([P._declare,P._public,P._protected,P._private,P._override]);let n=!1;if(Y(F.name)&&z.contextualKeyword===P._static){if($(),Cw()){Ew(e,!1);return}if(Sw()){nT();return}if(z.tokens[z.tokens.length-1].type=F._static,n=!0,Y(F.braceL)){z.tokens[z.tokens.length-1].contextId=t,pw();return}}Tw(e,n,t)}function Tw(e,t,n){if(L&&v5(t))return;if(J(F.star)){eT(n),Ew(e,!1);return}eT(n);let r=!1,i=z.tokens[z.tokens.length-1];i.contextualKeyword===P._constructor&&(r=!0),tT(),Cw()?Ew(e,r):Sw()?nT():i.contextualKeyword===P._async&&!_2()?(z.tokens[z.tokens.length-1].type=F._async,Y(F.star)&&G(),eT(n),tT(),Ew(e,!1)):(i.contextualKeyword===P._get||i.contextualKeyword===P._set)&&!(_2()&&Y(F.star))?(i.contextualKeyword===P._get?z.tokens[z.tokens.length-1].type=F._get:z.tokens[z.tokens.length-1].type=F._set,eT(n),Ew(e,!1)):i.contextualKeyword===P._accessor&&!_2()?(eT(n),nT()):_2()?nT():U()}function Ew(e,t){L?m8():R&&Y(F.lessThan)&&sS(),h9(e,t)}function eT(e){m9(e)}function tT(){if(L){let e=K(0);J(F.question),q(e)}}function nT(){if(L?(u4(F.bang),mx()):R&&Y(F.colon)&&nC(),Y(F.eq)){let e=z.tokens.length;G(),m7(),z.tokens[e].rhsEndIndex=z.tokens.length}v2()}function rT(e,t=!1){(!L||e&&!t||!V(P._implements))&&(Y(F.name)&&Sb(!0),L?m8():R&&Y(F.lessThan)&&sS())}function iT(){let e=z.tokens.length-1;L&&p5()||((R?Y(F.star)||V(P._type)&&d4()===F.star:Y(F.star))?R?uC():lT():oT()?($(),Y(F.comma)&&d4()===F.star?(H(F.comma),H(F.star),p2(P._as),$()):sT(),cT()):J(F._default)?aT():uT()?L?y5():R?lC():xC(!0):(dT(),cT()),z.tokens[e].rhsEndIndex=z.tokens.length)}function aT(){if(L&&g5()||R&&V(P._enum)&&(yC(),1))return;let e=z.start;J(F._function)?yw(e,!0,!0):V(P._async)&&d4()===F._function?(f2(P._async),J(F._function),yw(e,!0,!0)):Y(F._class)?xw(!0,!0):Y(F.at)?(wC(),xw(!0,!0)):(m7(),v2())}function oT(){if(L&&u5()||R&&Y(F.name)&&(z.contextualKeyword===P._type||z.contextualKeyword===P._interface||z.contextualKeyword===P._opaque||z.contextualKeyword===P._enum))return!1;if(Y(F.name))return z.contextualKeyword!==P._async;if(!Y(F._default))return!1;let e=m4(),t=p4(),n=t.type===F.name&&t.contextualKeyword===P._from;if(t.type===F.comma)return!0;if(n){let t=B.charCodeAt(h4(e+4));return t===I.quotationMark||t===I.apostrophe}return!1}function sT(){J(F.comma)&&dT()}function cT(){f2(P._from)&&(e9(),vT()),v2()}function lT(){H(F.star),V(P._as)&&(G(),z.tokens[z.tokens.length-1].type=F._as,$(),sT()),cT()}function uT(){return L&&u5()||R&&(V(P._type)||V(P._interface)||V(P._opaque)||V(P._enum))||z.type===F._var||z.type===F._const||z.type===F._let||z.type===F._function||z.type===F._class||V(P._async)||Y(F.at)}function dT(){let e=!0;for(H(F.braceL);!J(F.braceR)&&!z.error;){if(e)e=!1;else if(H(F.comma),J(F.braceR))break;fT()}}function fT(){L?h5():($(),z.tokens[z.tokens.length-1].identifierRole=W.ExportAccess,f2(P._as)&&$())}function pT(){let e=z.snapshot();return p2(P._module),f2(P._from)?V(P._from)?(z.restoreFromSnapshot(e),!0):(z.restoreFromSnapshot(e),!1):Y(F.comma)?(z.restoreFromSnapshot(e),!1):(z.restoreFromSnapshot(e),!0)}function mT(){if(L&&Y(F.name)&&d4()===F.eq)n5();else{if(L&&V(P._type)){let e=p4();if(e.type===F.name&&e.contextualKeyword!==P._from){if(p2(P._type),d4()===F.eq){n5();return}}else(e.type===F.star||e.type===F.braceL)&&p2(P._type)}Y(F.string)||(V(P._module)&&pT()&&G(),gT(),p2(P._from)),e9(),vT(),v2()}}function hT(){Cb()}function gT(){R&&fC();let e=!0;if(!(Y(F.name)&&(hT(),!J(F.comma)))){if(Y(F.star))G(),p2(P._as),hT();else for(H(F.braceL);!J(F.braceR)&&!z.error;){if(e)e=!1;else if(J(F.colon)&&U(`ES2015 named imports do not destructure. Use another statement for destructuring after the import.`),H(F.comma),J(F.braceR))break;_T()}}}function _T(){L?m5():R?pC():(Cb(),V(P._as)&&(z.tokens[z.tokens.length-1].identifierRole=W.ImportAccess,G(),Cb()))}function vT(){(Y(F._with)||V(P._assert)&&!h2())&&(G(),u9(!1,!1))}function yT(){return z.pos===0&&B.charCodeAt(0)===I.numberSign&&B.charCodeAt(1)===I.exclamationMark&&y4(2),_4(),function(){if(mw(F.eof),z.scopes.push(new t2(0,z.tokens.length,!0)),z.scopeDepth!==0)throw Error(`Invalid scope depth at end of file: ${z.scopeDepth}`);return new bT(z.tokens,z.scopes)}()}var bT=class{constructor(e,t){this.tokens=e,this.scopes=t}};function xT(e,t,n,r){if(r&&n)throw Error(`Cannot combine flow and typescript plugins.`);u2(e,t,n,r);let i=yT();if(z.error)throw s2(z.error);return i}function ST(e){let t=e.currentIndex(),n=0,r=e.currentToken();do{let i=e.tokens[t];if(i.isOptionalChainStart&&n++,i.isOptionalChainEnd&&n--,n+=i.numNullishCoalesceStarts,n-=i.numNullishCoalesceEnds,i.contextualKeyword===P._await&&i.identifierRole==null&&i.scopeDepth===r.scopeDepth)return!0;t+=1}while(n>0&&t<e.tokens.length);return!1}var CT=class e{__init(){this.resultCode=``}__init2(){this.resultMappings=Array(this.tokens.length)}__init3(){this.tokenIndex=0}constructor(t,n,r,i,a){this.code=t,this.tokens=n,this.isFlowEnabled=r,this.disableESTransforms=i,this.helperManager=a,e.prototype.__init.call(this),e.prototype.__init2.call(this),e.prototype.__init3.call(this)}snapshot(){return{resultCode:this.resultCode,tokenIndex:this.tokenIndex}}restoreToSnapshot(e){this.resultCode=e.resultCode,this.tokenIndex=e.tokenIndex}dangerouslyGetAndRemoveCodeSinceSnapshot(e){let t=this.resultCode.slice(e.resultCode.length);return this.resultCode=e.resultCode,t}reset(){this.resultCode=``,this.resultMappings=Array(this.tokens.length),this.tokenIndex=0}matchesContextualAtIndex(e,t){return this.matches1AtIndex(e,F.name)&&this.tokens[e].contextualKeyword===t}identifierNameAtIndex(e){return this.identifierNameForToken(this.tokens[e])}identifierNameAtRelativeIndex(e){return this.identifierNameForToken(this.tokenAtRelativeIndex(e))}identifierName(){return this.identifierNameForToken(this.currentToken())}identifierNameForToken(e){return this.code.slice(e.start,e.end)}rawCodeForToken(e){return this.code.slice(e.start,e.end)}stringValueAtIndex(e){return this.stringValueForToken(this.tokens[e])}stringValue(){return this.stringValueForToken(this.currentToken())}stringValueForToken(e){return this.code.slice(e.start+1,e.end-1)}matches1AtIndex(e,t){return this.tokens[e].type===t}matches2AtIndex(e,t,n){return this.tokens[e].type===t&&this.tokens[e+1].type===n}matches3AtIndex(e,t,n,r){return this.tokens[e].type===t&&this.tokens[e+1].type===n&&this.tokens[e+2].type===r}matches1(e){return this.tokens[this.tokenIndex].type===e}matches2(e,t){return this.tokens[this.tokenIndex].type===e&&this.tokens[this.tokenIndex+1].type===t}matches3(e,t,n){return this.tokens[this.tokenIndex].type===e&&this.tokens[this.tokenIndex+1].type===t&&this.tokens[this.tokenIndex+2].type===n}matches4(e,t,n,r){return this.tokens[this.tokenIndex].type===e&&this.tokens[this.tokenIndex+1].type===t&&this.tokens[this.tokenIndex+2].type===n&&this.tokens[this.tokenIndex+3].type===r}matches5(e,t,n,r,i){return this.tokens[this.tokenIndex].type===e&&this.tokens[this.tokenIndex+1].type===t&&this.tokens[this.tokenIndex+2].type===n&&this.tokens[this.tokenIndex+3].type===r&&this.tokens[this.tokenIndex+4].type===i}matchesContextual(e){return this.matchesContextualAtIndex(this.tokenIndex,e)}matchesContextIdAndLabel(e,t){return this.matches1(e)&&this.currentToken().contextId===t}previousWhitespaceAndComments(){let e=this.code.slice(this.tokenIndex>0?this.tokens[this.tokenIndex-1].end:0,this.tokenIndex<this.tokens.length?this.tokens[this.tokenIndex].start:this.code.length);return this.isFlowEnabled&&(e=e.replace(/@flow/g,``)),e}replaceToken(e){this.resultCode+=this.previousWhitespaceAndComments(),this.appendTokenPrefix(),this.resultMappings[this.tokenIndex]=this.resultCode.length,this.resultCode+=e,this.appendTokenSuffix(),this.tokenIndex++}replaceTokenTrimmingLeftWhitespace(e){this.resultCode+=this.previousWhitespaceAndComments().replace(/[^\r\n]/g,``),this.appendTokenPrefix(),this.resultMappings[this.tokenIndex]=this.resultCode.length,this.resultCode+=e,this.appendTokenSuffix(),this.tokenIndex++}removeInitialToken(){this.replaceToken(``)}removeToken(){this.replaceTokenTrimmingLeftWhitespace(``)}removeBalancedCode(){let e=0;for(;!this.isAtEnd();){if(this.matches1(F.braceL))e++;else if(this.matches1(F.braceR)){if(e===0)return;e--}this.removeToken()}}copyExpectedToken(e){if(this.tokens[this.tokenIndex].type!==e)throw Error(`Expected token ${e}`);this.copyToken()}copyToken(){this.resultCode+=this.previousWhitespaceAndComments(),this.appendTokenPrefix(),this.resultMappings[this.tokenIndex]=this.resultCode.length,this.resultCode+=this.code.slice(this.tokens[this.tokenIndex].start,this.tokens[this.tokenIndex].end),this.appendTokenSuffix(),this.tokenIndex++}copyTokenWithPrefix(e){this.resultCode+=this.previousWhitespaceAndComments(),this.appendTokenPrefix(),this.resultCode+=e,this.resultMappings[this.tokenIndex]=this.resultCode.length,this.resultCode+=this.code.slice(this.tokens[this.tokenIndex].start,this.tokens[this.tokenIndex].end),this.appendTokenSuffix(),this.tokenIndex++}appendTokenPrefix(){let e=this.currentToken();if((e.numNullishCoalesceStarts||e.isOptionalChainStart)&&(e.isAsyncOperation=ST(this)),!this.disableESTransforms){if(e.numNullishCoalesceStarts)for(let t=0;t<e.numNullishCoalesceStarts;t++)e.isAsyncOperation?(this.resultCode+=`await `,this.resultCode+=this.helperManager.getHelperName(`asyncNullishCoalesce`)):this.resultCode+=this.helperManager.getHelperName(`nullishCoalesce`),this.resultCode+=`(`;e.isOptionalChainStart&&(e.isAsyncOperation&&(this.resultCode+=`await `),this.tokenIndex>0&&this.tokenAtRelativeIndex(-1).type===F._delete?e.isAsyncOperation?this.resultCode+=this.helperManager.getHelperName(`asyncOptionalChainDelete`):this.resultCode+=this.helperManager.getHelperName(`optionalChainDelete`):e.isAsyncOperation?this.resultCode+=this.helperManager.getHelperName(`asyncOptionalChain`):this.resultCode+=this.helperManager.getHelperName(`optionalChain`),this.resultCode+=`([`)}}appendTokenSuffix(){let e=this.currentToken();if(e.isOptionalChainEnd&&!this.disableESTransforms&&(this.resultCode+=`])`),e.numNullishCoalesceEnds&&!this.disableESTransforms)for(let t=0;t<e.numNullishCoalesceEnds;t++)this.resultCode+=`))`}appendCode(e){this.resultCode+=e}currentToken(){return this.tokens[this.tokenIndex]}currentTokenCode(){let e=this.currentToken();return this.code.slice(e.start,e.end)}tokenAtRelativeIndex(e){return this.tokens[this.tokenIndex+e]}currentIndex(){return this.tokenIndex}nextToken(){if(this.tokenIndex===this.tokens.length)throw Error(`Unexpectedly reached end of input.`);this.tokenIndex++}previousToken(){this.tokenIndex--}finish(){if(this.tokenIndex!==this.tokens.length)throw Error(`Tried to finish processing tokens before reaching the end.`);return this.resultCode+=this.previousWhitespaceAndComments(),{code:this.resultCode,mappings:this.resultMappings}}isAtEnd(){return this.tokenIndex===this.tokens.length}};function wT(e,t,n,r){let i=t.snapshot(),a=ET(t),o=[],s=[],c=[],l=null,u=[],d=[],f=t.currentToken().contextId;if(f==null)throw Error(`Expected non-null class context ID on class open-brace.`);for(t.nextToken();!t.matchesContextIdAndLabel(F.braceR,f);)if(t.matchesContextual(P._constructor)&&!t.currentToken().isType)({constructorInitializerStatements:o,constructorInsertPos:l}=eE(t));else if(t.matches1(F.semi))r||d.push({start:t.currentIndex(),end:t.currentIndex()+1}),t.nextToken();else if(t.currentToken().isType)t.nextToken();else{let i=t.currentIndex(),a=!1,p=!1,m=!1;for(;tE(t.currentToken());)t.matches1(F._static)&&(a=!0),t.matches1(F.hash)&&(p=!0),(t.matches1(F._declare)||t.matches1(F._abstract))&&(m=!0),t.nextToken();if(a&&t.matches1(F.braceL)||p){TT(t,f);continue}if(t.matchesContextual(P._constructor)&&!t.currentToken().isType){({constructorInitializerStatements:o,constructorInsertPos:l}=eE(t));continue}let h=t.currentIndex();if(nE(t),t.matches1(F.lessThan)||t.matches1(F.parenL)){TT(t,f);continue}for(;t.currentToken().isType;)t.nextToken();if(t.matches1(F.eq)){let r=t.currentIndex(),i=t.currentToken().rhsEndIndex,o;if(i==null)throw Error(`Expected rhsEndIndex on class field assignment.`);for(t.nextToken();t.currentIndex()<i;)e.processToken();a?(o=n.claimFreeName(`__initStatic`),c.push(o)):(o=n.claimFreeName(`__init`),s.push(o)),u.push({initializerName:o,equalsIndex:r,start:h,end:t.currentIndex()})}else(!r||m)&&d.push({start:i,end:t.currentIndex()})}return t.restoreToSnapshot(i),r?{headerInfo:a,constructorInitializerStatements:o,instanceInitializerNames:[],staticInitializerNames:[],constructorInsertPos:l,fields:[],rangesToRemove:d}:{headerInfo:a,constructorInitializerStatements:o,instanceInitializerNames:s,staticInitializerNames:c,constructorInsertPos:l,fields:u,rangesToRemove:d}}function TT(e,t){for(e.nextToken();e.currentToken().contextId!==t;)e.nextToken();for(;tE(e.tokenAtRelativeIndex(-1));)e.previousToken()}function ET(e){let t=e.currentToken(),n=t.contextId;if(n==null)throw Error(`Expected context ID on class token.`);let r=t.isExpression;if(r==null)throw Error(`Expected isExpression on class token.`);let i=null,a=!1;for(e.nextToken(),e.matches1(F.name)&&(i=e.identifierName());!e.matchesContextIdAndLabel(F.braceL,n);)e.matches1(F._extends)&&!e.currentToken().isType&&(a=!0),e.nextToken();return{isExpression:r,className:i,hasSuperclass:a}}function eE(e){let t=[];e.nextToken();let n=e.currentToken().contextId;if(n==null)throw Error(`Expected context ID on open-paren starting constructor params.`);for(;!e.matchesContextIdAndLabel(F.parenR,n);)if(e.currentToken().contextId===n){if(e.nextToken(),tE(e.currentToken())){for(e.nextToken();tE(e.currentToken());)e.nextToken();let n=e.currentToken();if(n.type!==F.name)throw Error(`Expected identifier after access modifiers in constructor arg.`);let r=e.identifierNameForToken(n);t.push(`this.${r} = ${r}`)}}else e.nextToken();for(e.nextToken();e.currentToken().isType;)e.nextToken();let r=e.currentIndex(),i=!1;for(;!e.matchesContextIdAndLabel(F.braceR,n);){if(!i&&e.matches2(F._super,F.parenL)){e.nextToken();let t=e.currentToken().contextId;if(t==null)throw Error(`Expected a context ID on the super call`);for(;!e.matchesContextIdAndLabel(F.parenR,t);)e.nextToken();r=e.currentIndex(),i=!0}e.nextToken()}return e.nextToken(),{constructorInitializerStatements:t,constructorInsertPos:r}}function tE(e){return[F._async,F._get,F._set,F.plus,F.minus,F._readonly,F._static,F._public,F._private,F._protected,F._override,F._abstract,F.star,F._declare,F.hash].includes(e.type)}function nE(e){if(e.matches1(F.bracketL)){let t=e.currentToken().contextId;if(t==null)throw Error(`Expected class context ID on computed name open bracket.`);for(;!e.matchesContextIdAndLabel(F.bracketR,t);)e.nextToken();e.nextToken()}else e.nextToken()}function rE(e){if(e.removeInitialToken(),e.removeToken(),e.removeToken(),e.removeToken(),e.matches1(F.parenL))e.removeToken(),e.removeToken(),e.removeToken();else for(;e.matches1(F.dot);)e.removeToken(),e.removeToken()}var iE={typeDeclarations:new Set,valueDeclarations:new Set};function aE(e){let t=new Set,n=new Set;for(let r=0;r<e.tokens.length;r++){let i=e.tokens[r];i.type===F.name&&r4(i)&&(i.isType?t.add(e.identifierNameForToken(i)):n.add(e.identifierNameForToken(i)))}return{typeDeclarations:t,valueDeclarations:n}}function oE(e){let t=e.currentIndex();for(;!e.matches1AtIndex(t,F.braceR);)t++;return e.matchesContextualAtIndex(t+1,P._from)&&e.matches1AtIndex(t+2,F.string)}function sE(e){(e.matches2(F._with,F.braceL)||e.matches2(F.name,F.braceL)&&e.matchesContextual(P._assert))&&(e.removeToken(),e.removeToken(),e.removeBalancedCode(),e.removeToken())}function cE(e,t,n,r){if(!e||t)return!1;let i=n.currentToken();if(i.rhsEndIndex==null)throw Error(`Expected non-null rhsEndIndex on export token.`);let a=i.rhsEndIndex-n.currentIndex();if(a!==3&&!(a===4&&n.matches1AtIndex(i.rhsEndIndex-1,F.semi)))return!1;let o=n.tokenAtRelativeIndex(2);if(o.type!==F.name)return!1;let s=n.identifierNameForToken(o);return r.typeDeclarations.has(s)&&!r.valueDeclarations.has(s)}var lE=class e extends v3{__init(){this.hadExport=!1}__init2(){this.hadNamedExport=!1}__init3(){this.hadDefaultExport=!1}constructor(t,n,r,i,a,o,s,c,l,u,d,f){super(),this.rootTransformer=t,this.tokens=n,this.importProcessor=r,this.nameManager=i,this.helperManager=a,this.reactHotLoaderTransformer=o,this.enableLegacyBabel5ModuleInterop=s,this.enableLegacyTypeScriptModuleInterop=c,this.isTypeScriptTransformEnabled=l,this.isFlowTransformEnabled=u,this.preserveDynamicImport=d,this.keepUnusedImports=f,e.prototype.__init.call(this),e.prototype.__init2.call(this),e.prototype.__init3.call(this),this.declarationInfo=l?aE(n):iE}getPrefixCode(){let e=``;return this.hadExport&&(e+=`Object.defineProperty(exports, "__esModule", {value: true});`),e}getSuffixCode(){return this.enableLegacyBabel5ModuleInterop&&this.hadDefaultExport&&!this.hadNamedExport?`
module.exports = exports.default;
`:``}process(){return this.tokens.matches3(F._import,F.name,F.eq)?this.processImportEquals():this.tokens.matches1(F._import)?(this.processImport(),!0):this.tokens.matches2(F._export,F.eq)?(this.tokens.replaceToken(`module.exports`),!0):this.tokens.matches1(F._export)&&!this.tokens.currentToken().isType?(this.hadExport=!0,this.processExport()):this.tokens.matches2(F.name,F.postIncDec)&&this.processPostIncDec()?!0:this.tokens.matches1(F.name)||this.tokens.matches1(F.jsxName)?this.processIdentifier():this.tokens.matches1(F.eq)?this.processAssignment():this.tokens.matches1(F.assign)?this.processComplexAssignment():this.tokens.matches1(F.preIncDec)?this.processPreIncDec():!1}processImportEquals(){let e=this.tokens.identifierNameAtIndex(this.tokens.currentIndex()+1);return this.importProcessor.shouldAutomaticallyElideImportedName(e)?rE(this.tokens):this.tokens.replaceToken(`const`),!0}processImport(){if(this.tokens.matches2(F._import,F.parenL)){if(this.preserveDynamicImport){this.tokens.copyToken();return}let e=this.enableLegacyTypeScriptModuleInterop?``:`${this.helperManager.getHelperName(`interopRequireWildcard`)}(`;this.tokens.replaceToken(`Promise.resolve().then(() => ${e}require`);let t=this.tokens.currentToken().contextId;if(t==null)throw Error(`Expected context ID on dynamic import invocation.`);for(this.tokens.copyToken();!this.tokens.matchesContextIdAndLabel(F.parenR,t);)this.rootTransformer.processToken();this.tokens.replaceToken(e?`)))`:`))`)}else{if(this.removeImportAndDetectIfShouldElide())this.tokens.removeToken();else{let e=this.tokens.stringValue();this.tokens.replaceTokenTrimmingLeftWhitespace(this.importProcessor.claimImportCode(e)),this.tokens.appendCode(this.importProcessor.claimImportCode(e))}sE(this.tokens),this.tokens.matches1(F.semi)&&this.tokens.removeToken()}}removeImportAndDetectIfShouldElide(){if(this.tokens.removeInitialToken(),this.tokens.matchesContextual(P._type)&&!this.tokens.matches1AtIndex(this.tokens.currentIndex()+1,F.comma)&&!this.tokens.matchesContextualAtIndex(this.tokens.currentIndex()+1,P._from))return this.removeRemainingImport(),!0;if(this.tokens.matches1(F.name)||this.tokens.matches1(F.star))return this.removeRemainingImport(),!1;if(this.tokens.matches1(F.string))return!1;let e=!1,t=!1;for(;!this.tokens.matches1(F.string);)(!e&&this.tokens.matches1(F.braceL)||this.tokens.matches1(F.comma))&&(this.tokens.removeToken(),this.tokens.matches1(F.braceR)||(t=!0),this.tokens.matches2(F.name,F.comma)||this.tokens.matches2(F.name,F.braceR)||this.tokens.matches4(F.name,F.name,F.name,F.comma)||this.tokens.matches4(F.name,F.name,F.name,F.braceR))&&(e=!0),this.tokens.removeToken();return this.keepUnusedImports?!1:this.isTypeScriptTransformEnabled?!e:this.isFlowTransformEnabled?t&&!e:!1}removeRemainingImport(){for(;!this.tokens.matches1(F.string);)this.tokens.removeToken()}processIdentifier(){let e=this.tokens.currentToken();if(e.shadowsGlobal)return!1;if(e.identifierRole===W.ObjectShorthand)return this.processObjectShorthand();if(e.identifierRole!==W.Access)return!1;let t=this.importProcessor.getIdentifierReplacement(this.tokens.identifierNameForToken(e));if(!t)return!1;let n=this.tokens.currentIndex()+1;for(;n<this.tokens.tokens.length&&this.tokens.tokens[n].type===F.parenR;)n++;return this.tokens.tokens[n].type===F.parenL?this.tokens.tokenAtRelativeIndex(1).type===F.parenL&&this.tokens.tokenAtRelativeIndex(-1).type!==F._new?(this.tokens.replaceToken(`${t}.call(void 0, `),this.tokens.removeToken(),this.rootTransformer.processBalancedCode(),this.tokens.copyExpectedToken(F.parenR)):this.tokens.replaceToken(`(0, ${t})`):this.tokens.replaceToken(t),!0}processObjectShorthand(){let e=this.tokens.identifierName(),t=this.importProcessor.getIdentifierReplacement(e);return t?(this.tokens.replaceToken(`${e}: ${t}`),!0):!1}processExport(){if(this.tokens.matches2(F._export,F._enum)||this.tokens.matches3(F._export,F._const,F._enum))return this.hadNamedExport=!0,!1;if(this.tokens.matches2(F._export,F._default))return this.tokens.matches3(F._export,F._default,F._enum)?(this.hadDefaultExport=!0,!1):(this.processExportDefault(),!0);if(this.tokens.matches2(F._export,F.braceL))return this.processExportBindings(),!0;if(this.tokens.matches2(F._export,F.name)&&this.tokens.matchesContextualAtIndex(this.tokens.currentIndex()+1,P._type)){if(this.tokens.removeInitialToken(),this.tokens.removeToken(),this.tokens.matches1(F.braceL)){for(;!this.tokens.matches1(F.braceR);)this.tokens.removeToken();this.tokens.removeToken()}else this.tokens.removeToken(),this.tokens.matches1(F._as)&&(this.tokens.removeToken(),this.tokens.removeToken());return this.tokens.matchesContextual(P._from)&&this.tokens.matches1AtIndex(this.tokens.currentIndex()+1,F.string)&&(this.tokens.removeToken(),this.tokens.removeToken(),sE(this.tokens)),!0}if(this.hadNamedExport=!0,this.tokens.matches2(F._export,F._var)||this.tokens.matches2(F._export,F._let)||this.tokens.matches2(F._export,F._const))return this.processExportVar(),!0;if(this.tokens.matches2(F._export,F._function)||this.tokens.matches3(F._export,F.name,F._function))return this.processExportFunction(),!0;if(this.tokens.matches2(F._export,F._class)||this.tokens.matches3(F._export,F._abstract,F._class)||this.tokens.matches2(F._export,F.at))return this.processExportClass(),!0;if(this.tokens.matches2(F._export,F.star))return this.processExportStar(),!0;throw Error(`Unrecognized export syntax.`)}processAssignment(){let e=this.tokens.currentIndex(),t=this.tokens.tokens[e-1];if(t.isType||t.type!==F.name||t.shadowsGlobal||e>=2&&this.tokens.matches1AtIndex(e-2,F.dot)||e>=2&&[F._var,F._let,F._const].includes(this.tokens.tokens[e-2].type))return!1;let n=this.importProcessor.resolveExportBinding(this.tokens.identifierNameForToken(t));return n?(this.tokens.copyToken(),this.tokens.appendCode(` ${n} =`),!0):!1}processComplexAssignment(){let e=this.tokens.currentIndex(),t=this.tokens.tokens[e-1];if(t.type!==F.name||t.shadowsGlobal||e>=2&&this.tokens.matches1AtIndex(e-2,F.dot))return!1;let n=this.importProcessor.resolveExportBinding(this.tokens.identifierNameForToken(t));return n?(this.tokens.appendCode(` = ${n}`),this.tokens.copyToken(),!0):!1}processPreIncDec(){let e=this.tokens.currentIndex(),t=this.tokens.tokens[e+1];if(t.type!==F.name||t.shadowsGlobal||e+2<this.tokens.tokens.length&&(this.tokens.matches1AtIndex(e+2,F.dot)||this.tokens.matches1AtIndex(e+2,F.bracketL)||this.tokens.matches1AtIndex(e+2,F.parenL)))return!1;let n=this.tokens.identifierNameForToken(t),r=this.importProcessor.resolveExportBinding(n);return r?(this.tokens.appendCode(`${r} = `),this.tokens.copyToken(),!0):!1}processPostIncDec(){let e=this.tokens.currentIndex(),t=this.tokens.tokens[e],n=this.tokens.tokens[e+1];if(t.type!==F.name||t.shadowsGlobal||e>=1&&this.tokens.matches1AtIndex(e-1,F.dot))return!1;let r=this.tokens.identifierNameForToken(t),i=this.importProcessor.resolveExportBinding(r);if(!i)return!1;let a=this.tokens.rawCodeForToken(n),o=this.importProcessor.getIdentifierReplacement(r)||r;if(a===`++`)this.tokens.replaceToken(`(${o} = ${i} = ${o} + 1, ${o} - 1)`);else if(a===`--`)this.tokens.replaceToken(`(${o} = ${i} = ${o} - 1, ${o} + 1)`);else throw Error(`Unexpected operator: ${a}`);return this.tokens.removeToken(),!0}processExportDefault(){let e=!0;if(this.tokens.matches4(F._export,F._default,F._function,F.name)||this.tokens.matches5(F._export,F._default,F.name,F._function,F.name)&&this.tokens.matchesContextualAtIndex(this.tokens.currentIndex()+2,P._async)){this.tokens.removeInitialToken(),this.tokens.removeToken();let e=this.processNamedFunction();this.tokens.appendCode(` exports.default = ${e};`)}else if(this.tokens.matches4(F._export,F._default,F._class,F.name)||this.tokens.matches5(F._export,F._default,F._abstract,F._class,F.name)||this.tokens.matches3(F._export,F._default,F.at)){this.tokens.removeInitialToken(),this.tokens.removeToken(),this.copyDecorators(),this.tokens.matches1(F._abstract)&&this.tokens.removeToken();let e=this.rootTransformer.processNamedClass();this.tokens.appendCode(` exports.default = ${e};`)}else if(cE(this.isTypeScriptTransformEnabled,this.keepUnusedImports,this.tokens,this.declarationInfo))e=!1,this.tokens.removeInitialToken(),this.tokens.removeToken(),this.tokens.removeToken();else if(this.reactHotLoaderTransformer){let e=this.nameManager.claimFreeName(`_default`);this.tokens.replaceToken(`let ${e}; exports.`),this.tokens.copyToken(),this.tokens.appendCode(` = ${e} =`),this.reactHotLoaderTransformer.setExtractedDefaultExportName(e)}else this.tokens.replaceToken(`exports.`),this.tokens.copyToken(),this.tokens.appendCode(` =`);e&&(this.hadDefaultExport=!0)}copyDecorators(){for(;this.tokens.matches1(F.at);)if(this.tokens.copyToken(),this.tokens.matches1(F.parenL))this.tokens.copyExpectedToken(F.parenL),this.rootTransformer.processBalancedCode(),this.tokens.copyExpectedToken(F.parenR);else{for(this.tokens.copyExpectedToken(F.name);this.tokens.matches1(F.dot);)this.tokens.copyExpectedToken(F.dot),this.tokens.copyExpectedToken(F.name);this.tokens.matches1(F.parenL)&&(this.tokens.copyExpectedToken(F.parenL),this.rootTransformer.processBalancedCode(),this.tokens.copyExpectedToken(F.parenR))}}processExportVar(){this.isSimpleExportVar()?this.processSimpleExportVar():this.processComplexExportVar()}isSimpleExportVar(){let e=this.tokens.currentIndex();if(e++,e++,!this.tokens.matches1AtIndex(e,F.name))return!1;for(e++;e<this.tokens.tokens.length&&this.tokens.tokens[e].isType;)e++;return!!this.tokens.matches1AtIndex(e,F.eq)}processSimpleExportVar(){this.tokens.removeInitialToken(),this.tokens.copyToken();let e=this.tokens.identifierName();for(;!this.tokens.matches1(F.eq);)this.rootTransformer.processToken();let t=this.tokens.currentToken().rhsEndIndex;if(t==null)throw Error(`Expected = token with an end index.`);for(;this.tokens.currentIndex()<t;)this.rootTransformer.processToken();this.tokens.appendCode(`; exports.${e} = ${e}`)}processComplexExportVar(){this.tokens.removeInitialToken(),this.tokens.removeToken();let e=this.tokens.matches1(F.braceL);e&&this.tokens.appendCode(`(`);let t=0;for(;;)if(this.tokens.matches1(F.braceL)||this.tokens.matches1(F.dollarBraceL)||this.tokens.matches1(F.bracketL))t++,this.tokens.copyToken();else if(this.tokens.matches1(F.braceR)||this.tokens.matches1(F.bracketR))t--,this.tokens.copyToken();else if(t===0&&!this.tokens.matches1(F.name)&&!this.tokens.currentToken().isType)break;else if(this.tokens.matches1(F.eq)){let e=this.tokens.currentToken().rhsEndIndex;if(e==null)throw Error(`Expected = token with an end index.`);for(;this.tokens.currentIndex()<e;)this.rootTransformer.processToken()}else{let e=this.tokens.currentToken();if(t4(e)){let t=this.tokens.identifierName(),n=this.importProcessor.getIdentifierReplacement(t);if(n===null)throw Error(`Expected a replacement for ${t} in \`export var\` syntax.`);o4(e)&&(n=`${t}: ${n}`),this.tokens.replaceToken(n)}else this.rootTransformer.processToken()}if(e){let e=this.tokens.currentToken().rhsEndIndex;if(e==null)throw Error(`Expected = token with an end index.`);for(;this.tokens.currentIndex()<e;)this.rootTransformer.processToken();this.tokens.appendCode(`)`)}}processExportFunction(){this.tokens.replaceToken(``);let e=this.processNamedFunction();this.tokens.appendCode(` exports.${e} = ${e};`)}processNamedFunction(){if(this.tokens.matches1(F._function))this.tokens.copyToken();else if(this.tokens.matches2(F.name,F._function)){if(!this.tokens.matchesContextual(P._async))throw Error(`Expected async keyword in function export.`);this.tokens.copyToken(),this.tokens.copyToken()}if(this.tokens.matches1(F.star)&&this.tokens.copyToken(),!this.tokens.matches1(F.name))throw Error(`Expected identifier for exported function name.`);let e=this.tokens.identifierName();if(this.tokens.copyToken(),this.tokens.currentToken().isType)for(this.tokens.removeInitialToken();this.tokens.currentToken().isType;)this.tokens.removeToken();return this.tokens.copyExpectedToken(F.parenL),this.rootTransformer.processBalancedCode(),this.tokens.copyExpectedToken(F.parenR),this.rootTransformer.processPossibleTypeRange(),this.tokens.copyExpectedToken(F.braceL),this.rootTransformer.processBalancedCode(),this.tokens.copyExpectedToken(F.braceR),e}processExportClass(){this.tokens.removeInitialToken(),this.copyDecorators(),this.tokens.matches1(F._abstract)&&this.tokens.removeToken();let e=this.rootTransformer.processNamedClass();this.tokens.appendCode(` exports.${e} = ${e};`)}processExportBindings(){this.tokens.removeInitialToken(),this.tokens.removeToken();let e=oE(this.tokens),t=[];for(;;){if(this.tokens.matches1(F.braceR)){this.tokens.removeToken();break}let n=p3(this.tokens);for(;this.tokens.currentIndex()<n.endIndex;)this.tokens.removeToken();if(!(n.isType||!e&&this.shouldElideExportedIdentifier(n.leftName))){let e=n.rightName;e==="default"?this.hadDefaultExport=!0:this.hadNamedExport=!0;let r=n.leftName,i=this.importProcessor.getIdentifierReplacement(r);t.push(`exports.${e} = ${i||r};`)}if(this.tokens.matches1(F.braceR)){this.tokens.removeToken();break}if(this.tokens.matches2(F.comma,F.braceR)){this.tokens.removeToken(),this.tokens.removeToken();break}if(this.tokens.matches1(F.comma))this.tokens.removeToken();else throw Error(`Unexpected token: ${JSON.stringify(this.tokens.currentToken())}`)}if(this.tokens.matchesContextual(P._from)){this.tokens.removeToken();let e=this.tokens.stringValue();this.tokens.replaceTokenTrimmingLeftWhitespace(this.importProcessor.claimImportCode(e)),sE(this.tokens)}else this.tokens.appendCode(t.join(` `));this.tokens.matches1(F.semi)&&this.tokens.removeToken()}processExportStar(){for(this.tokens.removeInitialToken();!this.tokens.matches1(F.string);)this.tokens.removeToken();let e=this.tokens.stringValue();this.tokens.replaceTokenTrimmingLeftWhitespace(this.importProcessor.claimImportCode(e)),sE(this.tokens),this.tokens.matches1(F.semi)&&this.tokens.removeToken()}shouldElideExportedIdentifier(e){return this.isTypeScriptTransformEnabled&&!this.keepUnusedImports&&!this.declarationInfo.valueDeclarations.has(e)}},uE=class extends v3{constructor(e,t,n,r,i,a,o,s){super(),this.tokens=e,this.nameManager=t,this.helperManager=n,this.reactHotLoaderTransformer=r,this.isTypeScriptTransformEnabled=i,this.isFlowTransformEnabled=a,this.keepUnusedImports=o,this.nonTypeIdentifiers=i&&!o?e6(e,s):new Set,this.declarationInfo=i&&!o?aE(e):iE,this.injectCreateRequireForImportRequire=!!s.injectCreateRequireForImportRequire}process(){if(this.tokens.matches3(F._import,F.name,F.eq))return this.processImportEquals();if(this.tokens.matches4(F._import,F.name,F.name,F.eq)&&this.tokens.matchesContextualAtIndex(this.tokens.currentIndex()+1,P._type)){this.tokens.removeInitialToken();for(let e=0;e<7;e++)this.tokens.removeToken();return!0}if(this.tokens.matches2(F._export,F.eq))return this.tokens.replaceToken(`module.exports`),!0;if(this.tokens.matches5(F._export,F._import,F.name,F.name,F.eq)&&this.tokens.matchesContextualAtIndex(this.tokens.currentIndex()+2,P._type)){this.tokens.removeInitialToken();for(let e=0;e<8;e++)this.tokens.removeToken();return!0}if(this.tokens.matches1(F._import))return this.processImport();if(this.tokens.matches2(F._export,F._default))return this.processExportDefault();if(this.tokens.matches2(F._export,F.braceL))return this.processNamedExports();if(this.tokens.matches2(F._export,F.name)&&this.tokens.matchesContextualAtIndex(this.tokens.currentIndex()+1,P._type)){if(this.tokens.removeInitialToken(),this.tokens.removeToken(),this.tokens.matches1(F.braceL)){for(;!this.tokens.matches1(F.braceR);)this.tokens.removeToken();this.tokens.removeToken()}else this.tokens.removeToken(),this.tokens.matches1(F._as)&&(this.tokens.removeToken(),this.tokens.removeToken());return this.tokens.matchesContextual(P._from)&&this.tokens.matches1AtIndex(this.tokens.currentIndex()+1,F.string)&&(this.tokens.removeToken(),this.tokens.removeToken(),sE(this.tokens)),!0}return!1}processImportEquals(){let e=this.tokens.identifierNameAtIndex(this.tokens.currentIndex()+1);return this.shouldAutomaticallyElideImportedName(e)?rE(this.tokens):this.injectCreateRequireForImportRequire?(this.tokens.replaceToken(`const`),this.tokens.copyToken(),this.tokens.copyToken(),this.tokens.replaceToken(this.helperManager.getHelperName(`require`))):this.tokens.replaceToken(`const`),!0}processImport(){if(this.tokens.matches2(F._import,F.parenL))return!1;let e=this.tokens.snapshot();if(this.removeImportTypeBindings()){for(this.tokens.restoreToSnapshot(e);!this.tokens.matches1(F.string);)this.tokens.removeToken();this.tokens.removeToken(),sE(this.tokens),this.tokens.matches1(F.semi)&&this.tokens.removeToken()}return!0}removeImportTypeBindings(){if(this.tokens.copyExpectedToken(F._import),this.tokens.matchesContextual(P._type)&&!this.tokens.matches1AtIndex(this.tokens.currentIndex()+1,F.comma)&&!this.tokens.matchesContextualAtIndex(this.tokens.currentIndex()+1,P._from))return!0;if(this.tokens.matches1(F.string))return this.tokens.copyToken(),!1;this.tokens.matchesContextual(P._module)&&this.tokens.matchesContextualAtIndex(this.tokens.currentIndex()+2,P._from)&&this.tokens.copyToken();let e=!1,t=!1,n=!1;if(this.tokens.matches1(F.name)&&(this.shouldAutomaticallyElideImportedName(this.tokens.identifierName())?(this.tokens.removeToken(),this.tokens.matches1(F.comma)&&this.tokens.removeToken()):(e=!0,this.tokens.copyToken(),this.tokens.matches1(F.comma)&&(n=!0,this.tokens.removeToken()))),this.tokens.matches1(F.star))this.shouldAutomaticallyElideImportedName(this.tokens.identifierNameAtRelativeIndex(2))?(this.tokens.removeToken(),this.tokens.removeToken(),this.tokens.removeToken()):(n&&this.tokens.appendCode(`,`),e=!0,this.tokens.copyExpectedToken(F.star),this.tokens.copyExpectedToken(F.name),this.tokens.copyExpectedToken(F.name));else if(this.tokens.matches1(F.braceL)){for(n&&this.tokens.appendCode(`,`),this.tokens.copyToken();!this.tokens.matches1(F.braceR);){t=!0;let n=p3(this.tokens);if(n.isType||this.shouldAutomaticallyElideImportedName(n.rightName)){for(;this.tokens.currentIndex()<n.endIndex;)this.tokens.removeToken();this.tokens.matches1(F.comma)&&this.tokens.removeToken()}else{for(e=!0;this.tokens.currentIndex()<n.endIndex;)this.tokens.copyToken();this.tokens.matches1(F.comma)&&this.tokens.copyToken()}}this.tokens.copyExpectedToken(F.braceR)}return this.keepUnusedImports?!1:this.isTypeScriptTransformEnabled?!e:this.isFlowTransformEnabled?t&&!e:!1}shouldAutomaticallyElideImportedName(e){return this.isTypeScriptTransformEnabled&&!this.keepUnusedImports&&!this.nonTypeIdentifiers.has(e)}processExportDefault(){if(cE(this.isTypeScriptTransformEnabled,this.keepUnusedImports,this.tokens,this.declarationInfo))return this.tokens.removeInitialToken(),this.tokens.removeToken(),this.tokens.removeToken(),!0;if(!(this.tokens.matches4(F._export,F._default,F._function,F.name)||this.tokens.matches5(F._export,F._default,F.name,F._function,F.name)&&this.tokens.matchesContextualAtIndex(this.tokens.currentIndex()+2,P._async)||this.tokens.matches4(F._export,F._default,F._class,F.name)||this.tokens.matches5(F._export,F._default,F._abstract,F._class,F.name))&&this.reactHotLoaderTransformer){let e=this.nameManager.claimFreeName(`_default`);return this.tokens.replaceToken(`let ${e}; export`),this.tokens.copyToken(),this.tokens.appendCode(` ${e} =`),this.reactHotLoaderTransformer.setExtractedDefaultExportName(e),!0}return!1}processNamedExports(){if(!this.isTypeScriptTransformEnabled)return!1;this.tokens.copyExpectedToken(F._export),this.tokens.copyExpectedToken(F.braceL);let e=oE(this.tokens),t=!1;for(;!this.tokens.matches1(F.braceR);){let n=p3(this.tokens);if(n.isType||!e&&this.shouldElideExportedName(n.leftName)){for(;this.tokens.currentIndex()<n.endIndex;)this.tokens.removeToken();this.tokens.matches1(F.comma)&&this.tokens.removeToken()}else{for(t=!0;this.tokens.currentIndex()<n.endIndex;)this.tokens.copyToken();this.tokens.matches1(F.comma)&&this.tokens.copyToken()}}return this.tokens.copyExpectedToken(F.braceR),!this.keepUnusedImports&&e&&!t&&(this.tokens.removeToken(),this.tokens.removeToken(),sE(this.tokens)),!0}shouldElideExportedName(e){return this.isTypeScriptTransformEnabled&&!this.keepUnusedImports&&this.declarationInfo.typeDeclarations.has(e)&&!this.declarationInfo.valueDeclarations.has(e)}},dE=class extends v3{constructor(e,t,n){super(),this.rootTransformer=e,this.tokens=t,this.isImportsTransformEnabled=n}process(){return this.rootTransformer.processPossibleArrowParamEnd()||this.rootTransformer.processPossibleAsyncArrowWithTypeParams()||this.rootTransformer.processPossibleTypeRange()?!0:this.tokens.matches1(F._enum)?(this.processEnum(),!0):this.tokens.matches2(F._export,F._enum)?(this.processNamedExportEnum(),!0):this.tokens.matches3(F._export,F._default,F._enum)?(this.processDefaultExportEnum(),!0):!1}processNamedExportEnum(){if(this.isImportsTransformEnabled){this.tokens.removeInitialToken();let e=this.tokens.identifierNameAtRelativeIndex(1);this.processEnum(),this.tokens.appendCode(` exports.${e} = ${e};`)}else this.tokens.copyToken(),this.processEnum()}processDefaultExportEnum(){this.tokens.removeInitialToken(),this.tokens.removeToken();let e=this.tokens.identifierNameAtRelativeIndex(1);this.processEnum(),this.isImportsTransformEnabled?this.tokens.appendCode(` exports.default = ${e};`):this.tokens.appendCode(` export default ${e};`)}processEnum(){this.tokens.replaceToken(`const`),this.tokens.copyExpectedToken(F.name);let e=!1;this.tokens.matchesContextual(P._of)&&(this.tokens.removeToken(),e=this.tokens.matchesContextual(P._symbol),this.tokens.removeToken());let t=this.tokens.matches3(F.braceL,F.name,F.eq);this.tokens.appendCode(` = require("flow-enums-runtime")`);let n=!e&&!t;for(this.tokens.replaceTokenTrimmingLeftWhitespace(n?`.Mirrored([`:`({`);!this.tokens.matches1(F.braceR);){if(this.tokens.matches1(F.ellipsis)){this.tokens.removeToken();break}this.processEnumElement(e,t),this.tokens.matches1(F.comma)&&this.tokens.copyToken()}this.tokens.replaceToken(n?`]);`:`});`)}processEnumElement(e,t){if(e){let e=this.tokens.identifierName();this.tokens.copyToken(),this.tokens.appendCode(`: Symbol("${e}")`)}else t?(this.tokens.copyToken(),this.tokens.replaceTokenTrimmingLeftWhitespace(`:`),this.tokens.copyToken()):this.tokens.replaceToken(`"${this.tokens.identifierName()}"`)}};function fE(e){let t,n=e[0],r=1;for(;r<e.length;){let i=e[r],a=e[r+1];if(r+=2,(i===`optionalAccess`||i===`optionalCall`)&&n==null)return;i===`access`||i===`optionalAccess`?(t=n,n=a(n)):(i===`call`||i===`optionalCall`)&&(n=a((...e)=>n.call(t,...e)),t=void 0)}return n}var pE=`jest`,mE=[`mock`,`unmock`,`enableAutomock`,`disableAutomock`],hE=class e extends v3{__init(){this.hoistedFunctionNames=[]}constructor(t,n,r,i){super(),this.rootTransformer=t,this.tokens=n,this.nameManager=r,this.importProcessor=i,e.prototype.__init.call(this)}process(){return this.tokens.currentToken().scopeDepth===0&&this.tokens.matches4(F.name,F.dot,F.name,F.parenL)&&this.tokens.identifierName()===pE?!fE([this,`access`,e=>e.importProcessor,`optionalAccess`,e=>e.getGlobalNames,`call`,e=>e(),`optionalAccess`,e=>e.has,`call`,e=>e(pE)])&&this.extractHoistedCalls():!1}getHoistedCode(){return this.hoistedFunctionNames.length>0?this.hoistedFunctionNames.map(e=>`${e}();`).join(``):``}extractHoistedCalls(){this.tokens.removeToken();let e=!1;for(;this.tokens.matches3(F.dot,F.name,F.parenL);){let t=this.tokens.identifierNameAtIndex(this.tokens.currentIndex()+1);if(mE.includes(t)){let t=this.nameManager.claimFreeName(`__jestHoist`);this.hoistedFunctionNames.push(t),this.tokens.replaceToken(`function ${t}(){${pE}.`),this.tokens.copyToken(),this.tokens.copyToken(),this.rootTransformer.processBalancedCode(),this.tokens.copyExpectedToken(F.parenR),this.tokens.appendCode(`;}`),e=!1}else e?this.tokens.copyToken():this.tokens.replaceToken(`${pE}.`),this.tokens.copyToken(),this.tokens.copyToken(),this.rootTransformer.processBalancedCode(),this.tokens.copyExpectedToken(F.parenR),e=!0}return!0}},gE=class extends v3{constructor(e){super(),this.tokens=e}process(){if(this.tokens.matches1(F.num)){let e=this.tokens.currentTokenCode();if(e.includes(`_`))return this.tokens.replaceToken(e.replace(/_/g,``)),!0}return!1}},_E=class extends v3{constructor(e,t){super(),this.tokens=e,this.nameManager=t}process(){return this.tokens.matches2(F._catch,F.braceL)?(this.tokens.copyToken(),this.tokens.appendCode(` (${this.nameManager.claimFreeName(`e`)})`),!0):!1}},vE=class extends v3{constructor(e,t){super(),this.tokens=e,this.nameManager=t}process(){if(this.tokens.matches1(F.nullishCoalescing)){let e=this.tokens.currentToken();return this.tokens.tokens[e.nullishStartIndex].isAsyncOperation?this.tokens.replaceTokenTrimmingLeftWhitespace(`, async () => (`):this.tokens.replaceTokenTrimmingLeftWhitespace(`, () => (`),!0}if(this.tokens.matches1(F._delete)&&this.tokens.tokenAtRelativeIndex(1).isOptionalChainStart)return this.tokens.removeInitialToken(),!0;let e=this.tokens.currentToken().subscriptStartIndex;if(e!=null&&this.tokens.tokens[e].isOptionalChainStart&&this.tokens.tokenAtRelativeIndex(-1).type!==F._super){let t=this.nameManager.claimFreeName(`_`),n;if(n=e>0&&this.tokens.matches1AtIndex(e-1,F._delete)&&this.isLastSubscriptInChain()?`${t} => delete ${t}`:`${t} => ${t}`,this.tokens.tokens[e].isAsyncOperation&&(n=`async ${n}`),this.tokens.matches2(F.questionDot,F.parenL)||this.tokens.matches2(F.questionDot,F.lessThan))this.justSkippedSuper()&&this.tokens.appendCode(`.bind(this)`),this.tokens.replaceTokenTrimmingLeftWhitespace(`, 'optionalCall', ${n}`);else if(this.tokens.matches2(F.questionDot,F.bracketL))this.tokens.replaceTokenTrimmingLeftWhitespace(`, 'optionalAccess', ${n}`);else if(this.tokens.matches1(F.questionDot))this.tokens.replaceTokenTrimmingLeftWhitespace(`, 'optionalAccess', ${n}.`);else if(this.tokens.matches1(F.dot))this.tokens.replaceTokenTrimmingLeftWhitespace(`, 'access', ${n}.`);else if(this.tokens.matches1(F.bracketL))this.tokens.replaceTokenTrimmingLeftWhitespace(`, 'access', ${n}[`);else if(this.tokens.matches1(F.parenL))this.justSkippedSuper()&&this.tokens.appendCode(`.bind(this)`),this.tokens.replaceTokenTrimmingLeftWhitespace(`, 'call', ${n}(`);else throw Error(`Unexpected subscript operator in optional chain.`);return!0}return!1}isLastSubscriptInChain(){let e=0;for(let t=this.tokens.currentIndex()+1;;t++){if(t>=this.tokens.tokens.length)throw Error(`Reached the end of the code while finding the end of the access chain.`);if(this.tokens.tokens[t].isOptionalChainStart?e++:this.tokens.tokens[t].isOptionalChainEnd&&e--,e<0)return!0;if(e===0&&this.tokens.tokens[t].subscriptStartIndex!=null)return!1}}justSkippedSuper(){let e=0,t=this.tokens.currentIndex()-1;for(;;){if(t<0)throw Error(`Reached the start of the code while finding the start of the access chain.`);if(this.tokens.tokens[t].isOptionalChainStart?e--:this.tokens.tokens[t].isOptionalChainEnd&&e++,e<0)return!1;if(e===0&&this.tokens.tokens[t].subscriptStartIndex!=null)return this.tokens.tokens[t-1].type===F._super;t--}}},yE=class extends v3{constructor(e,t,n,r){super(),this.rootTransformer=e,this.tokens=t,this.importProcessor=n,this.options=r}process(){let e=this.tokens.currentIndex();if(this.tokens.identifierName()===`createReactClass`){let t=this.importProcessor&&this.importProcessor.getIdentifierReplacement(`createReactClass`);return t?this.tokens.replaceToken(`(0, ${t})`):this.tokens.copyToken(),this.tryProcessCreateClassCall(e),!0}if(this.tokens.matches3(F.name,F.dot,F.name)&&this.tokens.identifierName()===`React`&&this.tokens.identifierNameAtIndex(this.tokens.currentIndex()+2)===`createClass`){let t=this.importProcessor&&this.importProcessor.getIdentifierReplacement(`React`)||`React`;return t?(this.tokens.replaceToken(t),this.tokens.copyToken(),this.tokens.copyToken()):(this.tokens.copyToken(),this.tokens.copyToken(),this.tokens.copyToken()),this.tryProcessCreateClassCall(e),!0}return!1}tryProcessCreateClassCall(e){let t=this.findDisplayName(e);t&&this.classNeedsDisplayName()&&(this.tokens.copyExpectedToken(F.parenL),this.tokens.copyExpectedToken(F.braceL),this.tokens.appendCode(`displayName: '${t}',`),this.rootTransformer.processBalancedCode(),this.tokens.copyExpectedToken(F.braceR),this.tokens.copyExpectedToken(F.parenR))}findDisplayName(e){return e<2?null:this.tokens.matches2AtIndex(e-2,F.name,F.eq)||e>=2&&this.tokens.tokens[e-2].identifierRole===W.ObjectKey?this.tokens.identifierNameAtIndex(e-2):this.tokens.matches2AtIndex(e-2,F._export,F._default)?this.getDisplayNameFromFilename():null}getDisplayNameFromFilename(){let e=(this.options.filePath||`unknown`).split(`/`),t=e[e.length-1],n=t.lastIndexOf(`.`),r=n===-1?t:t.slice(0,n);return r===`index`&&e[e.length-2]?e[e.length-2]:r}classNeedsDisplayName(){let e=this.tokens.currentIndex();if(!this.tokens.matches2(F.parenL,F.braceL))return!1;let t=e+1,n=this.tokens.tokens[t].contextId;if(n==null)throw Error(`Expected non-null context ID on object open-brace.`);for(;e<this.tokens.tokens.length;e++){let t=this.tokens.tokens[e];if(t.type===F.braceR&&t.contextId===n){e++;break}if(this.tokens.identifierNameAtIndex(e)===`displayName`&&this.tokens.tokens[e].identifierRole===W.ObjectKey&&t.contextId===n)return!1}if(e===this.tokens.tokens.length)throw Error(`Unexpected end of input when processing React class.`);return this.tokens.matches1AtIndex(e,F.parenR)||this.tokens.matches2AtIndex(e,F.comma,F.parenR)}},bE=class e extends v3{__init(){this.extractedDefaultExportName=null}constructor(t,n){super(),this.tokens=t,this.filePath=n,e.prototype.__init.call(this)}setExtractedDefaultExportName(e){this.extractedDefaultExportName=e}getPrefixCode(){return`
      (function () {
        var enterModule = require('react-hot-loader').enterModule;
        enterModule && enterModule(module);
      })();`.replace(/\s+/g,` `).trim()}getSuffixCode(){let e=new Set;for(let t of this.tokens.tokens)!t.isType&&r4(t)&&t.identifierRole!==W.ImportDeclaration&&e.add(this.tokens.identifierNameForToken(t));let t=Array.from(e).map(e=>({variableName:e,uniqueLocalName:e}));return this.extractedDefaultExportName&&t.push({variableName:this.extractedDefaultExportName,uniqueLocalName:`default`}),`
;(function () {
  var reactHotLoader = require('react-hot-loader').default;
  var leaveModule = require('react-hot-loader').leaveModule;
  if (!reactHotLoader) {
    return;
  }
${t.map(({variableName:e,uniqueLocalName:t})=>`  reactHotLoader.register(${e}, "${t}", ${JSON.stringify(this.filePath||``)});`).join(`
`)}
  leaveModule(module);
})();`}process(){return!1}},xE=new Set(`break.case.catch.class.const.continue.debugger.default.delete.do.else.export.extends.finally.for.function.if.import.in.instanceof.new.return.super.switch.this.throw.try.typeof.var.void.while.with.yield.enum.implements.interface.let.package.private.protected.public.static.await.false.null.true`.split(`.`));function SE(e){if(e.length===0||!w2[e.charCodeAt(0)])return!1;for(let t=1;t<e.length;t++)if(!C2[e.charCodeAt(t)])return!1;return!xE.has(e)}var CE=class extends v3{constructor(e,t,n){super(),this.rootTransformer=e,this.tokens=t,this.isImportsTransformEnabled=n}process(){return this.rootTransformer.processPossibleArrowParamEnd()||this.rootTransformer.processPossibleAsyncArrowWithTypeParams()||this.rootTransformer.processPossibleTypeRange()?!0:this.tokens.matches1(F._public)||this.tokens.matches1(F._protected)||this.tokens.matches1(F._private)||this.tokens.matches1(F._abstract)||this.tokens.matches1(F._readonly)||this.tokens.matches1(F._override)||this.tokens.matches1(F.nonNullAssertion)?(this.tokens.removeInitialToken(),!0):this.tokens.matches1(F._enum)||this.tokens.matches2(F._const,F._enum)?(this.processEnum(),!0):this.tokens.matches2(F._export,F._enum)||this.tokens.matches3(F._export,F._const,F._enum)?(this.processEnum(!0),!0):!1}processEnum(e=!1){for(this.tokens.removeInitialToken();this.tokens.matches1(F._const)||this.tokens.matches1(F._enum);)this.tokens.removeToken();let t=this.tokens.identifierName();this.tokens.removeToken(),e&&!this.isImportsTransformEnabled&&this.tokens.appendCode(`export `),this.tokens.appendCode(`var ${t}; (function (${t})`),this.tokens.copyExpectedToken(F.braceL),this.processEnumBody(t),this.tokens.copyExpectedToken(F.braceR),e&&this.isImportsTransformEnabled?this.tokens.appendCode(`)(${t} || (exports.${t} = ${t} = {}));`):this.tokens.appendCode(`)(${t} || (${t} = {}));`)}processEnumBody(e){let t=null;for(;!this.tokens.matches1(F.braceR);){let{nameStringCode:n,variableName:r}=this.extractEnumKeyInfo(this.tokens.currentToken());this.tokens.removeInitialToken(),this.tokens.matches3(F.eq,F.string,F.comma)||this.tokens.matches3(F.eq,F.string,F.braceR)?this.processStringLiteralEnumMember(e,n,r):this.tokens.matches1(F.eq)?this.processExplicitValueEnumMember(e,n,r):this.processImplicitValueEnumMember(e,n,r,t),this.tokens.matches1(F.comma)&&this.tokens.removeToken(),t=r??`${e}[${n}]`}}extractEnumKeyInfo(e){if(e.type===F.name){let t=this.tokens.identifierNameForToken(e);return{nameStringCode:`"${t}"`,variableName:SE(t)?t:null}}if(e.type===F.string){let t=this.tokens.stringValueForToken(e);return{nameStringCode:this.tokens.code.slice(e.start,e.end),variableName:SE(t)?t:null}}throw Error(`Expected name or string at beginning of enum element.`)}processStringLiteralEnumMember(e,t,n){n==null?(this.tokens.appendCode(`${e}[${t}]`),this.tokens.copyToken(),this.tokens.copyToken(),this.tokens.appendCode(`;`)):(this.tokens.appendCode(`const ${n}`),this.tokens.copyToken(),this.tokens.copyToken(),this.tokens.appendCode(`; ${e}[${t}] = ${n};`))}processExplicitValueEnumMember(e,t,n){let r=this.tokens.currentToken().rhsEndIndex;if(r==null)throw Error(`Expected rhsEndIndex on enum assign.`);if(n!=null){for(this.tokens.appendCode(`const ${n}`),this.tokens.copyToken();this.tokens.currentIndex()<r;)this.rootTransformer.processToken();this.tokens.appendCode(`; ${e}[${e}[${t}] = ${n}] = ${t};`)}else{for(this.tokens.appendCode(`${e}[${e}[${t}]`),this.tokens.copyToken();this.tokens.currentIndex()<r;)this.rootTransformer.processToken();this.tokens.appendCode(`] = ${t};`)}}processImplicitValueEnumMember(e,t,n,r){let i=r==null?`0`:`${r} + 1`;n!=null&&(this.tokens.appendCode(`const ${n} = ${i}; `),i=n),this.tokens.appendCode(`${e}[${e}[${t}] = ${i}] = ${t};`)}},wE=class e{__init(){this.transformers=[]}__init2(){this.generatedVariables=[]}constructor(t,n,r,i){e.prototype.__init.call(this),e.prototype.__init2.call(this),this.nameManager=t.nameManager,this.helperManager=t.helperManager;let{tokenProcessor:a,importProcessor:o}=t;this.tokens=a,this.isImportsTransformEnabled=n.includes(`imports`),this.isReactHotLoaderTransformEnabled=n.includes(`react-hot-loader`),this.disableESTransforms=!!i.disableESTransforms,i.disableESTransforms||(this.transformers.push(new vE(a,this.nameManager)),this.transformers.push(new gE(a)),this.transformers.push(new _E(a,this.nameManager))),n.includes(`jsx`)&&(i.jsxRuntime!==`preserve`&&this.transformers.push(new y3(this,a,o,this.nameManager,i)),this.transformers.push(new yE(this,a,o,i)));let s=null;if(n.includes(`react-hot-loader`)){if(!i.filePath)throw Error(`filePath is required when using the react-hot-loader transform.`);s=new bE(a,i.filePath),this.transformers.push(s)}if(n.includes(`imports`)){if(o===null)throw Error(`Expected non-null importProcessor with imports transform enabled.`);this.transformers.push(new lE(this,a,o,this.nameManager,this.helperManager,s,r,!!i.enableLegacyTypeScriptModuleInterop,n.includes(`typescript`),n.includes(`flow`),!!i.preserveDynamicImport,!!i.keepUnusedImports))}else this.transformers.push(new uE(a,this.nameManager,this.helperManager,s,n.includes(`typescript`),n.includes(`flow`),!!i.keepUnusedImports,i));n.includes(`flow`)&&this.transformers.push(new dE(this,a,n.includes(`imports`))),n.includes(`typescript`)&&this.transformers.push(new CE(this,a,n.includes(`imports`))),n.includes(`jest`)&&this.transformers.push(new hE(this,a,this.nameManager,o))}transform(){this.tokens.reset(),this.processBalancedCode();let e=this.isImportsTransformEnabled?`"use strict";`:``;for(let t of this.transformers)e+=t.getPrefixCode();e+=this.helperManager.emitHelpers(),e+=this.generatedVariables.map(e=>` var ${e};`).join(``);for(let t of this.transformers)e+=t.getHoistedCode();let t=``;for(let e of this.transformers)t+=e.getSuffixCode();let n=this.tokens.finish(),{code:r}=n;if(r.startsWith(`#!`)){let i=r.indexOf(`
`);return i===-1&&(i=r.length,r+=`
`),{code:r.slice(0,i+1)+e+r.slice(i+1)+t,mappings:this.shiftMappings(n.mappings,e.length)}}return{code:e+r+t,mappings:this.shiftMappings(n.mappings,e.length)}}processBalancedCode(){let e=0,t=0;for(;!this.tokens.isAtEnd();){if(this.tokens.matches1(F.braceL)||this.tokens.matches1(F.dollarBraceL))e++;else if(this.tokens.matches1(F.braceR)){if(e===0)return;e--}if(this.tokens.matches1(F.parenL))t++;else if(this.tokens.matches1(F.parenR)){if(t===0)return;t--}this.processToken()}}processToken(){if(this.tokens.matches1(F._class))this.processClass();else{for(let e of this.transformers)if(e.process())return;this.tokens.copyToken()}}processNamedClass(){if(!this.tokens.matches2(F._class,F.name))throw Error(`Expected identifier for exported class name.`);let e=this.tokens.identifierNameAtIndex(this.tokens.currentIndex()+1);return this.processClass(),e}processClass(){let e=wT(this,this.tokens,this.nameManager,this.disableESTransforms),t=(e.headerInfo.isExpression||!e.headerInfo.className)&&e.staticInitializerNames.length+e.instanceInitializerNames.length>0,n=e.headerInfo.className;t&&(n=this.nameManager.claimFreeName(`_class`),this.generatedVariables.push(n),this.tokens.appendCode(` (${n} =`));let r=this.tokens.currentToken().contextId;if(r==null)throw Error(`Expected class to have a context ID.`);for(this.tokens.copyExpectedToken(F._class);!this.tokens.matchesContextIdAndLabel(F.braceL,r);)this.processToken();this.processClassBody(e,n);let i=e.staticInitializerNames.map(e=>`${n}.${e}()`);t?this.tokens.appendCode(`, ${i.map(e=>`${e}, `).join(``)}${n})`):e.staticInitializerNames.length>0&&this.tokens.appendCode(` ${i.map(e=>`${e};`).join(` `)}`)}processClassBody(e,t){let{headerInfo:n,constructorInsertPos:r,constructorInitializerStatements:i,fields:a,instanceInitializerNames:o,rangesToRemove:s}=e,c=0,l=0,u=this.tokens.currentToken().contextId;if(u==null)throw Error(`Expected non-null context ID on class.`);this.tokens.copyExpectedToken(F.braceL),this.isReactHotLoaderTransformEnabled&&this.tokens.appendCode(`__reactstandin__regenerateByEval(key, code) {this[key] = eval(code);}`);let d=i.length+o.length>0;if(r===null&&d){let e=this.makeConstructorInitCode(i,o,t);if(n.hasSuperclass){let t=this.nameManager.claimFreeName(`args`);this.tokens.appendCode(`constructor(...${t}) { super(...${t}); ${e}; }`)}else this.tokens.appendCode(`constructor() { ${e}; }`)}for(;!this.tokens.matchesContextIdAndLabel(F.braceR,u);)if(c<a.length&&this.tokens.currentIndex()===a[c].start){let e=!1;for(this.tokens.matches1(F.bracketL)?this.tokens.copyTokenWithPrefix(`${a[c].initializerName}() {this`):this.tokens.matches1(F.string)||this.tokens.matches1(F.num)?(this.tokens.copyTokenWithPrefix(`${a[c].initializerName}() {this[`),e=!0):this.tokens.copyTokenWithPrefix(`${a[c].initializerName}() {this.`);this.tokens.currentIndex()<a[c].end;)e&&this.tokens.currentIndex()===a[c].equalsIndex&&this.tokens.appendCode(`]`),this.processToken();this.tokens.appendCode(`}`),c++}else if(l<s.length&&this.tokens.currentIndex()>=s[l].start){for(this.tokens.currentIndex()<s[l].end&&this.tokens.removeInitialToken();this.tokens.currentIndex()<s[l].end;)this.tokens.removeToken();l++}else this.tokens.currentIndex()===r&&(this.tokens.copyToken(),d&&this.tokens.appendCode(`;${this.makeConstructorInitCode(i,o,t)};`)),this.processToken();this.tokens.copyExpectedToken(F.braceR)}makeConstructorInitCode(e,t,n){return[...e,...t.map(e=>`${n}.prototype.${e}.call(this)`)].join(`;`)}processPossibleArrowParamEnd(){if(this.tokens.matches2(F.parenR,F.colon)&&this.tokens.tokenAtRelativeIndex(1).isType){let e=this.tokens.currentIndex()+1;for(;this.tokens.tokens[e].isType;)e++;if(this.tokens.matches1AtIndex(e,F.arrow)){for(this.tokens.removeInitialToken();this.tokens.currentIndex()<e;)this.tokens.removeToken();return this.tokens.replaceTokenTrimmingLeftWhitespace(`) =>`),!0}}return!1}processPossibleAsyncArrowWithTypeParams(){if(!this.tokens.matchesContextual(P._async)&&!this.tokens.matches1(F._async))return!1;let e=this.tokens.tokenAtRelativeIndex(1);if(e.type!==F.lessThan||!e.isType)return!1;let t=this.tokens.currentIndex()+1;for(;this.tokens.tokens[t].isType;)t++;if(this.tokens.matches1AtIndex(t,F.parenL)){for(this.tokens.replaceToken(`async (`),this.tokens.removeInitialToken();this.tokens.currentIndex()<t;)this.tokens.removeToken();return this.tokens.removeToken(),this.processBalancedCode(),this.processToken(),!0}return!1}processPossibleTypeRange(){if(this.tokens.currentToken().isType){for(this.tokens.removeInitialToken();this.tokens.currentToken().isType;)this.tokens.removeToken();return!0}return!1}shiftMappings(e,t){for(let n=0;n<e.length;n++){let r=e[n];r!==void 0&&(e[n]=r+t)}return e}};t((e=>{e.__esModule=!0,e.LinesAndColumns=void 0;var t=`
`,n=`\r`;e.LinesAndColumns=function(){function e(e){this.string=e;for(var r=[0],i=0;i<e.length;)switch(e[i]){case t:i+=t.length,r.push(i);break;case n:i+=n.length,e[i]===t&&(i+=t.length),r.push(i);break;default:i++}this.offsets=r}return e.prototype.locationForIndex=function(e){if(e<0||e>this.string.length)return null;for(var t=0,n=this.offsets;n[t+1]<=e;)t++;var r=e-n[t];return{line:t,column:r}},e.prototype.indexForLocation=function(e){var t=e.line,n=e.column;return t<0||t>=this.offsets.length||n<0||n>this.lengthOfLine(t)?null:this.offsets[t]+n},e.prototype.lengthOfLine=function(e){var t=this.offsets[e];return(e===this.offsets.length-1?this.string.length:this.offsets[e+1])-t},e}()}))();function TE(e){let t=new Set;for(let n=0;n<e.tokens.length;n++)e.matches1AtIndex(n,F._import)&&!e.matches3AtIndex(n,F._import,F.name,F.eq)&&EE(e,n,t);return t}function EE(e,t,n){t++,e.matches1AtIndex(t,F.parenL)||(e.matches1AtIndex(t,F.name)&&(n.add(e.identifierNameAtIndex(t)),t++,e.matches1AtIndex(t,F.comma)&&t++),e.matches1AtIndex(t,F.star)&&(t+=2,n.add(e.identifierNameAtIndex(t)),t++),e.matches1AtIndex(t,F.braceL)&&(t++,eD(e,t,n)))}function eD(e,t,n){for(;;){if(e.matches1AtIndex(t,F.braceR))return;let r=p3(e,t);if(t=r.endIndex,r.isType||n.add(r.rightName),e.matches2AtIndex(t,F.comma,F.braceR)||e.matches1AtIndex(t,F.braceR))return;if(e.matches1AtIndex(t,F.comma))t++;else throw Error(`Unexpected token: ${JSON.stringify(e.tokens[t])}`)}}function tD(e,t){{let e=t;yb.strictCheck(e)}try{let n=nD(e,t),r=new wE(n,t.transforms,!!t.enableLegacyBabel5ModuleInterop,t).transform(),i={code:r.code};if(t.sourceMapOptions){if(!t.filePath)throw Error(`filePath must be specified when generating a source map.`);i={...i,sourceMap:ob(r,t.filePath,t.sourceMapOptions,e,n.tokenProcessor.tokens)}}return i}catch(e){throw t.filePath&&(e.message=`Error transforming ${t.filePath}: ${e.message}`),e}}function nD(e,t){let n=t.transforms.includes(`jsx`),r=t.transforms.includes(`typescript`),i=t.transforms.includes(`flow`),a=t.disableESTransforms===!0,o=xT(e,n,r,i),s=o.tokens,c=o.scopes,l=new hb(e,s),u=new lb(l),d=new CT(e,s,i,a,u),f=!!t.enableLegacyTypeScriptModuleInterop,p=null;return t.transforms.includes(`imports`)?((p=new t6(l,d,f,t,t.transforms.includes(`typescript`),!!t.keepUnusedImports,u)).preprocessTokens(),ub(d,c,p.getGlobalNames()),t.transforms.includes(`typescript`)&&!t.keepUnusedImports&&p.pruneTypeOnlyImports()):t.transforms.includes(`typescript`)&&!t.keepUnusedImports&&ub(d,c,TE(d)),{tokenProcessor:d,scopes:c,nameManager:l,importProcessor:p,helperManager:u}}function rD(e,t,n){let r=n?.outputFiles?.find(e=>e.name.endsWith(`.js`))?.text;if(!r)try{r=tD(e,{transforms:[`typescript`],filePath:t}).code}catch(e){throw Error(`Failed to transpile ${t} as TypeScript: ${e.message??String(e)}`)}return r.replace(/^(?:import|export)\s+.*(?:from\s+)?["'][^"']*["'];?\s*$/gm,``).replace(/^\s*export\s*\{[^}]*\};?\s*$/gm,``).replace(/^(?:const|let|var)\s+\{[^}]*\}\s*=\s*require\s*\([^)]*\);?\s*$/gm,``).replace(/^\s+/,``)}function iD(e){return e===`logic`||e===`clock`||e===`reset`}function aD(e){return e.kind===`string`?`string`:e.is4state?`FourStateSignalValue`:`bigint`}function oD(e,t){return`${function(e){return Object.values(e).some(e=>e.kind!==`clock`&&e.direction!==`output`&&e.is4state)}(t)?`import type { FourStateSignalValue, ModuleDefinition } from "@celox-sim/celox";`:`import type { ModuleDefinition } from "@celox-sim/celox";`}

export interface ${e}Ports {
${Object.entries(t).filter(([,e])=>e.kind!==`clock`).map(([e,t])=>{let n=t.kind===`string`?`string`:`bigint`;return t.isArray?`  readonly ${e}: { at(i: number): ${n};${t.direction===`output`?``:` set(i: number, value: ${aD(t)}): void;`} readonly length: number };`:t.direction===`output`?`  readonly ${e}: ${n};`:[`  get ${e}(): ${n};`,`  set ${e}(value: ${aD(t)});`].join(`
`)}).join(`
`)}
}

export declare const ${e}: ModuleDefinition<${e}Ports>;
`}function sD(e){let t={};for(let[n,r]of Object.entries(e)){let e=r.kind??r.type??`logic`,i=e===`clock`||e===`reset`||e===`bit`||e===`string`?e:`logic`;t[n]={direction:r.direction===`output`||r.direction===`inout`?r.direction:`input`,kind:i,width:r.width||1,is4state:r.is4state??r.is_4state??iD(i),...r.arrayDims?.length?{isArray:!0}:{}}}return t}function cD(e){let t={},n=/(\w+)\s*:\s*(input|output|inout)\s+(?:'[_a-zA-Z]*\s+)?(logic|bit|clock|reset)(?:<(\d+)>)?/g,r;for(;(r=n.exec(e))!==null;){let e=r[3];t[r[1]]={direction:r[2],kind:e,width:r[4]?parseInt(r[4],10):1,is4state:iD(e)}}return t}function lD(e){let t=``,n=e;do t=String.fromCharCode(n%94+33)+t,n=Math.floor(n/94)-1;while(n>=0);return t}function uD(e,t,n){return e===1?`${t}${n}`:`b${t.toString(2)} ${n}`}function dD(e){let t=[];t.push(`$date`,`  ${new Date().toISOString()}`,`$end`),t.push(`$version celox-playground $end`),t.push(`$timescale 1ps $end`),t.push(`$scope module top $end`);let n=e.signals.map((e,t)=>lD(t));for(let r=0;r<e.signals.length;r++)t.push(`$var wire ${e.signals[r].width} ${n[r]} ${e.signals[r].name} $end`);if(t.push(`$upscope $end`),t.push(`$enddefinitions $end`),t.push(`$dumpvars`),e.snapshots.length>0)for(let r=0;r<e.signals.length;r++)t.push(uD(e.signals[r].width,e.snapshots[0].values[r],n[r]));t.push(`$end`);let r=null;for(let i of e.snapshots){t.push(`#${i.timestamp}`);for(let a=0;a<e.signals.length;a++)r&&r[a]===i.values[a]||t.push(uD(e.signals[a].width,i.values[a],n[a]));r=[...i.values]}return`${t.join(`
`)}
`}var fD=[{value:`hex`,label:`Hex`},{value:`dec`,label:`Dec`},{value:`oct`,label:`Oct`},{value:`bin`,label:`Bin`}];function pD(e,t,n){switch(n){case`hex`:return`0x${e.toString(16).toUpperCase()}`;case`dec`:return e.toString(10);case`oct`:return`0o${e.toString(8)}`;case`bin`:return`0b${e.toString(2).padStart(t,`0`)}`}}function mD(e){return e<=8?`dec`:`hex`}var hD=`#0d1117`,gD=`#161b22`,_D=`#3fb950`,vD=`#58a6ff`,yD=`#0d2847`,bD=`#8b949e`,xD=`#21262d`,SD=`#c9d1d9`,CD=`#8b949e`,wD=`#e94560`,TD=`#0f1419`,ED=30,eO=150,tO=26,nO=5,rO=3,iO=class{canvas;ctx;trace=null;scrollX=0;scrollY=0;pxPerUnit=4;cursorTime=null;container;resizeObs;radixMap=new Map;ctxMenu=null;constructor(e){this.container=e,this.canvas=document.createElement(`canvas`),this.canvas.style.cssText=`display:block;width:100%;height:100%;`,e.appendChild(this.canvas),this.ctx=this.canvas.getContext(`2d`),this.canvas.addEventListener(`wheel`,this.onWheel.bind(this),{passive:!1}),this.canvas.addEventListener(`click`,this.onClick.bind(this)),this.canvas.addEventListener(`contextmenu`,this.onContextMenu.bind(this)),this.resizeObs=new ResizeObserver(()=>this.render()),this.resizeObs.observe(e)}setTrace(e){if(this.trace=e,e.snapshots.length>1){let t=e.snapshots[e.snapshots.length-1].timestamp,n=this.container.clientWidth-eO-60;t>0&&n>0&&(this.pxPerUnit=Math.max(.5,Math.min(40,n/t)))}this.scrollX=0,this.scrollY=0,this.cursorTime=null,this.render()}hasTrace(){return this.trace!==null&&this.trace.snapshots.length>0}fit(){if(!this.trace||this.trace.snapshots.length<2)return;let e=this.trace.snapshots[this.trace.snapshots.length-1].timestamp,t=this.container.clientWidth-eO-60;e>0&&t>0&&(this.pxPerUnit=Math.max(.5,Math.min(40,t/e))),this.scrollX=0,this.render()}zoomIn(){this.pxPerUnit=Math.min(100,this.pxPerUnit*1.4),this.render()}zoomOut(){this.pxPerUnit=Math.max(.1,this.pxPerUnit/1.4),this.render()}render(){let e=window.devicePixelRatio||1,t=this.container.clientWidth,n=this.container.clientHeight;if(t===0||n===0)return;this.canvas.width=t*e,this.canvas.height=n*e,this.canvas.style.width=`${t}px`,this.canvas.style.height=`${n}px`;let r=this.ctx;if(r.setTransform(e,0,0,e,0,0),!this.trace||this.trace.snapshots.length===0){r.fillStyle=hD,r.fillRect(0,0,t,n),r.fillStyle=CD,r.font=`13px system-ui, sans-serif`,r.textAlign=`center`,r.fillText(`No waveform data. Use sim.dump(timestamp) in your test.`,t/2,n/2);return}let{signals:i,snapshots:a}=this.trace,o=a[a.length-1].timestamp,s=e=>eO+e*this.pxPerUnit-this.scrollX;r.fillStyle=hD,r.fillRect(0,0,t,n);for(let e=0;e<i.length;e++){let i=tO+e*ED-this.scrollY;i+ED<tO||i>n||e%2==1&&(r.fillStyle=TD,r.fillRect(eO,Math.max(tO,i),t-eO,ED))}let c=this.tickInterval(),l=Math.floor(this.scrollX/this.pxPerUnit/c)*c;r.strokeStyle=xD,r.lineWidth=1;for(let e=l;e<=o+c;e+=c){let i=s(e);i<eO||i>t||(r.beginPath(),r.moveTo(i,tO),r.lineTo(i,n),r.stroke())}r.save(),r.beginPath(),r.rect(eO,tO,t-eO,n-tO),r.clip();for(let e=0;e<i.length;e++){let i=tO+e*ED-this.scrollY;i+ED<tO||i>n||this.drawTrace(r,e,i,t,s)}if(r.restore(),this.cursorTime!==null){let e=s(this.cursorTime);e>=eO&&e<=t&&(r.strokeStyle=wD,r.lineWidth=1,r.setLineDash([4,3]),r.beginPath(),r.moveTo(e,tO),r.lineTo(e,n),r.stroke(),r.setLineDash([]))}r.strokeStyle=xD,r.lineWidth=1;for(let e=0;e<=i.length;e++){let i=tO+e*ED-this.scrollY;i<tO||i>n||(r.beginPath(),r.moveTo(0,i),r.lineTo(t,i),r.stroke())}r.fillStyle=gD,r.fillRect(0,tO,eO,n-tO),r.strokeStyle=xD,r.lineWidth=1,r.beginPath(),r.moveTo(eO,0),r.lineTo(eO,n),r.stroke();for(let e=0;e<i.length;e++){let t=tO+e*ED-this.scrollY;if(t+ED<tO||t>n)continue;r.strokeStyle=xD,r.beginPath(),r.moveTo(0,t+ED),r.lineTo(eO,t+ED),r.stroke(),r.fillStyle=SD,r.font=`11px "Fira Code", monospace`,r.textAlign=`right`;let a=i[e].name,o=t+ED/2+4;if(r.fillText(a,140,o),i[e].width>1){let t=this.getRadix(i[e].name,i[e].width);r.fillStyle=CD,r.font=`9px system-ui, sans-serif`,r.textAlign=`right`,r.fillText(`[${i[e].width-1}:0] ${t}`,140,o+11)}}if(this.cursorTime!==null){let e=this.findSnapshotAt(this.cursorTime);if(e>=0)for(let t=0;t<i.length;t++){let o=tO+t*ED-this.scrollY;if(o+ED<tO||o>n)continue;let s=a[e].values[t],c=i[t],l=this.getRadix(c.name,c.width),u=c.width===1?`${s}`:pD(s,c.width,l);r.fillStyle=wD,r.font=`9px monospace`,r.textAlign=`left`,r.fillText(u,6,o+ED/2+4)}}r.fillStyle=gD,r.fillRect(0,0,t,tO),r.strokeStyle=xD,r.lineWidth=1,r.beginPath(),r.moveTo(0,tO),r.lineTo(t,tO),r.stroke(),r.fillStyle=bD,r.font=`10px system-ui, sans-serif`,r.textAlign=`center`;for(let e=l;e<=o+c;e+=c){let n=s(e);n<130||n>t+20||(r.strokeStyle=bD,r.beginPath(),r.moveTo(n,21),r.lineTo(n,tO),r.stroke(),r.fillText(`${e}`,n,18))}if(this.cursorTime!==null){let e=s(this.cursorTime);e>=eO&&e<=t&&(r.fillStyle=wD,r.font=`bold 10px system-ui, sans-serif`,r.textAlign=`center`,r.fillText(`t=${this.cursorTime}`,e,12))}r.fillStyle=CD,r.font=`10px system-ui, sans-serif`,r.textAlign=`center`,r.fillText(`ns`,eO/2,18)}clear(){this.trace=null,this.render()}destroy(){this.resizeObs.disconnect(),this.canvas.remove()}drawTrace(e,t,n,r,i){let{signals:a,snapshots:o}=this.trace,s=a[t],c=n+nO,l=n+ED-nO,u=(c+l)/2;o.length!==0&&(s.width===1?this.draw1bit(e,t,c,l,r,i):this.drawBus(e,t,c,l,u,r,i))}draw1bit(e,t,n,r,i,a){let{snapshots:o}=this.trace;e.strokeStyle=_D,e.lineWidth=1.5,e.beginPath();let s=!1;for(let c=0;c<o.length;c++){let l=o[c].values[t],u=a(o[c].timestamp),d=l?n:r,f=c<o.length-1?a(o[c+1].timestamp):Math.max(u+30,i);if(!(f<eO&&c<o.length-1)){if(!s)e.moveTo(Math.max(eO,u),d),s=!0;else{let i=o[c-1].values[t],a=i?n:r;e.lineTo(u,a),i!==l&&e.lineTo(u,d)}e.lineTo(Math.min(f,i+10),d)}}e.stroke()}drawBus(e,t,n,r,i,a,o){let{signals:s,snapshots:c}=this.trace,l=s[t];for(let s=0;s<c.length;s++){let u=c[s].values[t],d=o(c[s].timestamp),f=s<c.length-1?o(c[s+1].timestamp):Math.max(d+50,a);if(f<eO||d>a)continue;let p=Math.max(eO,d),m=Math.min(a+10,f),h=p+(d>=eO?rO:0);e.fillStyle=yD,e.beginPath(),e.moveTo(h,n),e.lineTo(m,n),e.lineTo(m,r),e.lineTo(h,r),e.closePath(),e.fill(),e.strokeStyle=vD,e.lineWidth=1,e.beginPath(),e.moveTo(h,n),e.lineTo(m,n),e.stroke(),e.beginPath(),e.moveTo(h,r),e.lineTo(m,r),e.stroke(),d>=eO&&(e.beginPath(),e.moveTo(d,i),e.lineTo(d+rO,n),e.stroke(),e.beginPath(),e.moveTo(d,i),e.lineTo(d+rO,r),e.stroke());let g=m-h-4;if(g>18){let t=this.getRadix(l.name,l.width),n=pD(u,l.width,t);e.fillStyle=SD,e.font=`10px "Fira Code", monospace`,e.textAlign=`center`,e.fillText(n,(h+m)/2,i+3,g)}}}tickInterval(){let e=60/this.pxPerUnit,t=10**Math.floor(Math.log10(e)),n=e/t;return Math.max(1,(n<=1?1:n<=2?2:n<=5?5:10)*t)}findSnapshotAt(e){let t=this.trace.snapshots;if(t.length===0)return-1;let n=0,r=t.length-1;for(;n<r;){let i=n+r+1>>>1;t[i].timestamp<=e?n=i:r=i-1}return t[n].timestamp<=e?n:-1}onWheel(e){if(e.preventDefault(),e.ctrlKey||e.metaKey){let t=this.canvas.getBoundingClientRect(),n=e.clientX-t.left,r=(n-eO+this.scrollX)/this.pxPerUnit,i=e.deltaY>0?.8:1.25;this.pxPerUnit=Math.max(.1,Math.min(100,this.pxPerUnit*i)),this.scrollX=r*this.pxPerUnit-(n-eO),this.scrollX=Math.max(0,this.scrollX)}else if(e.shiftKey)this.scrollX=Math.max(0,this.scrollX+e.deltaY);else if(this.trace){let t=Math.max(0,this.trace.signals.length*ED-(this.container.clientHeight-tO));this.scrollY=Math.max(0,Math.min(t,this.scrollY+e.deltaY))}this.render()}onClick(e){this.dismissCtxMenu();let t=this.canvas.getBoundingClientRect(),n=e.clientX-t.left;n>eO&&(this.cursorTime=Math.max(0,Math.round((n-eO+this.scrollX)/this.pxPerUnit)),this.render())}getRadix(e,t){return this.radixMap.get(e)??mD(t)}signalAtY(e){let t=e-this.canvas.getBoundingClientRect().top,n=Math.floor((t-tO+this.scrollY)/ED);return!this.trace||n<0||n>=this.trace.signals.length?-1:n}onContextMenu(e){let t=this.canvas.getBoundingClientRect();if(e.clientX-t.left>eO)return;let n=this.signalAtY(e.clientY);if(n<0||!this.trace)return;let r=this.trace.signals[n];if(r.width<=1)return;e.preventDefault(),this.dismissCtxMenu();let i=document.createElement(`div`);i.style.cssText=`
			position: fixed; left: ${e.clientX}px; top: ${e.clientY}px;
			background: #1c2333; border: 1px solid #0f3460; border-radius: 4px;
			padding: 4px 0; z-index: 9999; font-size: 12px; font-family: system-ui, sans-serif;
			box-shadow: 0 4px 12px rgba(0,0,0,0.5); min-width: 100px;
		`;let a=this.getRadix(r.name,r.width);for(let e of fD){let t=document.createElement(`div`);t.textContent=e.label,t.style.cssText=`
				padding: 4px 16px; cursor: pointer; color: ${e.value===a?`#e94560`:`#c9d1d9`};
				font-weight: ${e.value===a?`600`:`400`};
			`,t.addEventListener(`mouseenter`,()=>{t.style.background=`#0f3460`}),t.addEventListener(`mouseleave`,()=>{t.style.background=`transparent`}),t.addEventListener(`click`,()=>{this.radixMap.set(r.name,e.value),this.dismissCtxMenu(),this.render()}),i.appendChild(t)}document.body.appendChild(i),this.ctxMenu=i;let o=()=>{this.dismissCtxMenu(),document.removeEventListener(`click`,o)};setTimeout(()=>document.addEventListener(`click`,o),0)}dismissCtxMenu(){this.ctxMenu&&=(this.ctxMenu.remove(),null)}},aO=`[project]
name    = "playground"
version = "0.1.0"

[build]
clock_type = "posedge"
reset_type = "async_low"
sources    = ["src"]
`,oO=`[simulation]
max_steps = 100
`,sO={adder:{veryl:`module Adder (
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
  .log-info { color: #58a6ff; } .log-error { color: #f85149; } .log-success { color: #3fb950; }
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
  <select id="examples"><option value="">-- Example --</option><option value="adder">Adder</option><option value="counter">Counter (Simulator)</option><option value="counter_sim">Counter (Simulation)</option><option value="counter_vcd">Counter (Waveform)</option><option value="four_state">4-State</option><option value="sv_adder">SV: Adder</option><option value="sv_counter">SV: Counter (Simulation)</option><option value="sv_counter_vcd">SV: Counter (Waveform)</option><option value="sv_alu">SV: ALU</option></select>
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
</div>`;var cO=document.getElementById(`console`),lO=document.getElementById(`run`),uO=document.getElementById(`share`),dO=document.getElementById(`status`),fO=document.getElementById(`examples`),pO=document.getElementById(`run-target`),mO=document.getElementById(`run-args`),hO=document.getElementById(`tab-bar`),gO=document.getElementById(`console-panel`),_O=document.getElementById(`waveform-panel`),vO=document.getElementById(`wv-badge`);function yO(e,t=``){let n=document.createElement(`span`);t&&(n.className=t),n.textContent=`${e}
`,cO.appendChild(n),cO.scrollTop=cO.scrollHeight}var bO=document.querySelectorAll(`.right-tab`);function xO(e){for(let t of bO)t.classList.toggle(`active`,t.dataset.tab===e);gO.classList.toggle(`active`,e===`console`),_O.classList.toggle(`active`,e===`waveform`),e===`waveform`&&SO.render()}for(let e of bO)e.addEventListener(`click`,()=>xO(e.dataset.tab));var SO=new iO(document.getElementById(`waveform-container`)),CO=document.getElementById(`wv-trace-select`),wO=[],TO=null,EO=[],ek=[];function tk(e){ek.length>0&&(wO.push({label:e,trace:{signals:[...EO],snapshots:ek}}),ek=[])}function nk(e){e<0||e>=wO.length||(TO=wO[e].trace,SO.setTrace(TO),CO.value=String(e))}document.getElementById(`wv-zoom-in`).addEventListener(`click`,()=>SO.zoomIn()),document.getElementById(`wv-zoom-out`).addEventListener(`click`,()=>SO.zoomOut()),document.getElementById(`wv-fit`).addEventListener(`click`,()=>SO.fit()),CO.addEventListener(`change`,()=>nk(Number(CO.value))),document.getElementById(`wv-download`).addEventListener(`click`,()=>{if(!TO)return;let e=dD(TO),t=new Blob([e],{type:`text/plain`}),n=URL.createObjectURL(t),r=document.createElement(`a`);r.href=n,r.download=`${(CO.selectedOptions[0]?.textContent??`dump`).replace(/[^a-zA-Z0-9_-]/g,`_`)}.vcd`,r.click(),URL.revokeObjectURL(n)});var rk={theme:`celox-dark`,fontSize:13,fontFamily:`'Fira Code', monospace`,minimap:{enabled:!1},scrollBeyondLastLine:!1,automaticLayout:!0,tabSize:4,padding:{top:8}},ik=u;ik.typescriptDefaults.setEagerModelSync(!0);var ak=function(e){return{target:C0(e.ScriptTarget,[`ES2022`,`ES2021`,`ES2020`]),module:C0(e.ModuleKind,[`ES2022`,`ES2020`,`ESNext`]),moduleResolution:C0(e.ModuleResolutionKind,[`Bundler`,`NodeNext`,`Node16`,`NodeJs`,`Node`]),lib:[...w0],allowArbitraryExtensions:!0,esModuleInterop:!0,skipLibCheck:!0,strict:!0,noEmit:!0,rootDirs:[`file:///src`,`file:///test`,`file:///.celox/src`],paths:{"@celox-sim/celox":[`file:///node_modules/@celox-sim/celox/index.d.ts`],"@celox-sim/celox/*":[`file:///node_modules/@celox-sim/celox/*.d.ts`,`file:///node_modules/@celox-sim/celox/dist/*.d.ts`]}}}(ik);ik.typescriptDefaults.setCompilerOptions(ak),ik.javascriptDefaults.setCompilerOptions(ak),ik.typescriptDefaults.setDiagnosticsOptions({noSemanticValidation:!1,noSyntaxValidation:!1});var ok=i.create(document.getElementById(`editor`),{...rk,language:`veryl`,value:``}),sk=new Map,ck=null;function lk(e,t){let r=sk.get(e);if(r)return r.model.setValue(t),r;let a=f0(e)?u0(e)?`systemverilog`:d0(e)?`veryl`:`plaintext`:e.endsWith(`.ts`)||e.endsWith(`.tsx`)?`typescript`:e.endsWith(`.js`)?`javascript`:e.endsWith(`.toml`)?`toml`:`plaintext`,o=n.parse(`file:///${e}`),s=i.createModel(t,a,o),c={path:e,model:s,viewState:null};return sk.set(e,c),(a===`veryl`||a===`systemverilog`)&&s.onDidChangeContent(()=>aA()),c}function uk(e){return sk.get(e)??null}function dk(){for(let e of sk.values())e.model.dispose();sk.clear(),ck=null}function fk(e){let t=sk.get(e);if(t){if(t.model.dispose(),sk.delete(e),ck===e){let e=[...sk.keys()];if(ck=e.length>0?e[e.length-1]:null){let e=sk.get(ck);ok.setModel(e.model),e.viewState&&ok.restoreViewState(e.viewState)}else ok.setModel(null)}mk()}}function pk(e){let t=sk.get(e);if(t){if(ck){let e=sk.get(ck);e&&(e.viewState=ok.saveViewState())}ck=e,ok.setModel(t.model),t.viewState&&ok.restoreViewState(t.viewState),ok.focus(),mk()}}function mk(){hO.innerHTML=``;for(let[e]of sk){let t=document.createElement(`div`);t.className=`tab${e===ck?` active`:``}`;let n=e.lastIndexOf(`/`);if(n>=0){let r=document.createElement(`span`);r.className=`folder`,r.textContent=e.substring(0,n+1),t.appendChild(r),t.appendChild(document.createTextNode(e.substring(n+1)))}else t.textContent=e;let r=document.createElement(`span`);r.className=`tab-close`,r.textContent=`×`,r.title=`Close`,r.addEventListener(`click`,t=>{t.stopPropagation(),fk(e)}),t.appendChild(r),t.addEventListener(`click`,()=>pk(e)),t.addEventListener(`dblclick`,n=>{n.stopPropagation(),_k(e,t)}),hO.appendChild(t)}let e=document.createElement(`div`);e.className=`tab-add`,e.textContent=`+`,e.title=`New file`,e.addEventListener(`click`,yk),hO.appendChild(e),gk()}function hk(e){return/\.test\.[tj]sx?$/.test(e)}function gk(){let e=pO.value;pO.innerHTML=``;let t=document.createElement(`option`);t.value=`*`,t.textContent=`All tests`,pO.appendChild(t);for(let[e]of sk){if(!hk(e))continue;let t=document.createElement(`option`);t.value=e,t.textContent=e,pO.appendChild(t)}e&&[...pO.options].some(t=>t.value===e)&&(pO.value=e)}function _k(e,t){let n=document.createElement(`input`);n.className=`tab-rename`,n.value=e;let r=e.lastIndexOf(`/`);t.innerHTML=``,t.appendChild(n),n.focus(),n.setSelectionRange(r+1,e.length);let i=()=>{let t=n.value.trim();t&&t!==e?vk(e,t):mk()};n.addEventListener(`blur`,i),n.addEventListener(`keydown`,e=>{e.key===`Enter`&&(e.preventDefault(),n.blur()),e.key===`Escape`&&(n.removeEventListener(`blur`,i),mk())})}function vk(e,t){if(sk.has(t)){mk();return}let n=sk.get(e);if(!n){mk();return}let r=n.model.getValue(),i=n.viewState,a=ck===e;n.model.dispose(),sk.delete(e);let o=lk(t,r);o.viewState=i,a&&(ck=t,ok.setModel(o.model),o.viewState&&ok.restoreViewState(o.viewState)),mk()}function yk(){let e=document.createElement(`input`);e.className=`tab-rename`,e.value=`src/`,e.placeholder=`path/to/file.veryl or file.sv`;let t=hO.querySelector(`.tab-add`);hO.insertBefore(e,t),e.focus(),e.setSelectionRange(e.value.length,e.value.length);let n=()=>{let t=e.value.trim();t&&!sk.has(t)?(lk(t,``),pk(t)):mk()};e.addEventListener(`blur`,n),e.addEventListener(`keydown`,t=>{t.key===`Enter`&&(t.preventDefault(),e.blur()),t.key===`Escape`&&(e.removeEventListener(`blur`,n),mk())})}ik.typescriptDefaults.addExtraLib(`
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
`,`file:///vitest.d.ts`);var bk=Object.assign({"../../celox/dist/checkpoint.d.ts":`/**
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
//# sourceMappingURL=wasm-edges.d.ts.map`});for(let e of ev(bk))ik.typescriptDefaults.addExtraLib(e.content,e.filePath);var xk=null;function Sk(){let e=[];for(let t of sk.values())f0(t.path)&&e.push({path:t.path,content:t.model.getValue(),model:t.model});return e}function Ck(){return Sk().map(({content:e,path:t})=>({content:e,path:t}))}function wk(){return Sk()[0]??null}function Tk(){for(let e of Sk()){let t=p0(e.content);if(t.length>0)return t[0]}return null}function Ek(e){let t=e.replace(/\\/g,`/`);for(let e of Sk())if(e.path===t||t.endsWith(`/${e.path}`)||e.path.endsWith(`/${t}`))return e.model;return null}function eA(e){if(e===`*`){let e=[];for(let[t,n]of sk)hk(t)&&e.push({path:t,source:n.model.getValue()});return e}let t=sk.get(e);return t?[{path:e,source:t.model.getValue()}]:[]}function tA(e,t=Tk()??`Top`,n,r){xk&&xk.dispose();let i=r||oD(t,e),a=[`veryl`,`sv`,`svh`].map(e=>`
declare module "./${t}.${e}" {
${i}
}

declare module "../src/${t}.${e}" {
${i}
}
`).join(`
`);xk=ik.typescriptDefaults.addExtraLib(a,`file:///celox-sim.d.ts`);let o=m0(t,Sk(),n??wk()?.path);for(let e of o)ik.typescriptDefaults.addExtraLib(i,`file:///${e}`)}function nA(e){let t=[],n=/╭─\[(?:[\w./]+):(\d+):(\d+)\]/g,i=/[×✕⚠]\s+(.+)/g,a=[],o;for(;(o=i.exec(e))!==null;)a.push(o[1].trim());let s=(wk()?.content??``).split(`
`),c=0;for(;(o=n.exec(e))!==null;){let e=parseInt(o[1],10),n=parseInt(o[2],10),i=n+1,l=s[e-1];if(l){let e=l.substring(n-1).match(/^\w+/);e&&(i=n+e[0].length)}t.push({severity:r.Error,message:a[c]||`Veryl error`,startLineNumber:e,startColumn:n,endLineNumber:e,endColumn:i}),c++}if(t.length===0&&e.trim()){let n=e.match(/(?:Parse error|Unexpected token):\s*(.+?)(?:\n|$)/);n&&t.push({severity:r.Error,message:n[1],startLineNumber:1,startColumn:1,endLineNumber:1,endColumn:1})}return t}var rA,iA=0;function aA(){clearTimeout(rA);let e=++iA;rA=setTimeout(async()=>{let t=wk(),n=t?.model??null,a=Ck();if(cA&&a.length>0)try{let t=JSON.parse(await sA.genTsFromSourceLatest(a));if(e!==iA)return;let o=Tk(),s=t.modules?.find(e=>e.moduleName===o)??t.modules?.[0];s?.ports&&tA(sD(s.ports),s.moduleName,s.sourceFile,u0(s.sourceFile??``)?s.dtsContent:void 0);{let e=e=>({severity:e.severity===`error`?r.Error:r.Warning,message:e.message+(e.help?`
${e.help}`:``)+(e.url?`
${e.url}`:``),startLineNumber:e.line,startColumn:e.column,endLineNumber:e.endLine??e.line,endColumn:e.endColumn??e.column+1}),a=(t.warnings||[]).flatMap(e=>nA(e)).map(e=>({...e,severity:r.Warning})),o=new Map;for(let r of t.diagnostics||[]){let t=typeof r.file==`string`&&Ek(r.file)||n;if(!t)continue;let i=o.get(t)??[];i.push(e(r)),o.set(t,i)}n&&a.length>0&&o.set(n,[...o.get(n)??[],...a]);for(let e of Sk())i.setModelMarkers(e.model,`veryl`,o.get(e.model)??[])}return}catch(t){if(e!==iA)return;if(n){let e=nA(t.message||String(t));i.setModelMarkers(n,`veryl`,e)}}if(e===iA&&t){let e=function(e){return u0(e.path)?S0(e.content):cD(e.content)}(t);Object.keys(e).length>0&&tA(e)}},500)}var oA=aA,sA=new l0,cA=!1;sm(vg),sm(pg);var lA=tm;async function uA(){cO.innerHTML=``,lO.disabled=!0,dO.textContent=`Compiling…`,EO=[],ek=[],wO=[],TO=null,CO.innerHTML=``,vO.classList.remove(`visible`),vO.textContent=``;let e=pO.value;if(!e){yO(`[error] No test file selected`,`log-error`),dO.textContent=`Error`,lO.disabled=!1;return}let t=mO.value.trim(),n=eA(e);if(n.length===0)yO(`[error] No test files found`,`log-error`),dO.textContent=`Error`,lO.disabled=!1;else try{let e=Ck();if(e.length===0)throw Error(`No HDL source file found`);let r=Tk();if(!r)throw Error(`No module found in HDL source`);let i=performance.now(),a=await(async()=>{try{return JSON.parse(await sA.genTsFromSource(e))}catch{return null}})(),[o,s]=await Promise.all([sA.compile(e,r,{fourState:!1}),sA.compile(e,r,{fourState:!0})]),c=Object.values(o.layout).some(e=>e.type_kind===`string`)?(await l(async()=>{let{WasmRuntimeHeap:e}=await import(`./celox-wasm-loader-DyaG-3Wx.js`);return{WasmRuntimeHeap:e}},__vite__mapDeps([21,22]))).WasmRuntimeHeap:void 0;yO(`[compile] ${(performance.now()-i).toFixed(0)}ms — ${Object.keys(o.layout).length} signals, ${Object.keys(o.events).length} events`,`log-success`);let u=(e,t,n)=>{EO.length===0&&EO.push(...t),ek.push({timestamp:e,values:n})},d=e=>e?.fourState===!0?s:o,f=(a?.modules||[]).map(e=>e.moduleName).filter(Boolean);if(f.length===0)for(let e of Sk())f.push(...p0(e.content));let p={create(e,t){return dy(d(t),u,c?new c:void 0)}},m={create(e,t){return fy(d(t),u,c?new c:void 0)}},h={};for(let e of f)h[e]={__celox_module:!0,name:e};let g={log:(...e)=>yO(e.map(String).join(` `)),warn:(...e)=>yO(e.map(String).join(` `),`log-warn`),error:(...e)=>yO(e.map(String).join(` `),`log-error`),info:(...e)=>yO(e.map(String).join(` `),`log-info`)},ee=null;if(t){let e=t.match(/(?:--grep|-t)\s+(?:"([^"]+)"|'([^']+)'|(\S+))/);e&&(ee=new RegExp(e[1]||e[2]||e[3],`i`))}let te=[];dO.textContent=`Running…`;for(let{path:e,source:t}of n){let n=rD(t,e),r=[];function i(e,t){r.push(e),t(),r.pop()}function a(t,n){te.push({name:t,fn:n,suite:[...r],file:e})}a.skip=(e,t)=>{},i.skip=(e,t)=>{};let o=[`describe`,`it`,`test`,`expect`,`beforeEach`,`afterEach`,`Simulator`,`Simulation`,`FourState`,`X`,`Z`,`console`,...f],s=[i,a,a,lA,()=>{},()=>{},p,m,rv,tv,nv,g,...f.map(e=>h[e])];Function(...o,n)(...s)}let ne=ee?te.filter(e=>{let t=[...e.suite,e.name].join(` > `);return ee.test(t)}):te,re=0,_=0,ie=te.length-ne.length,v=``,ae=performance.now();for(let e of ne){e.file!==v&&(yO(`
 ${e.file}`,`log-info`),v=e.file);let t=[...e.suite,e.name].join(` > `);ek=[];try{await e.fn(),re++,yO(`   PASS  ${t}`,`log-success`)}catch(e){_++,yO(`   FAIL  ${t}`,`log-error`),yO(`         ${e.message}`,`log-error`)}tk(t)}let oe=performance.now();yO(``,``);let se=[],ce=new Set(ne.map(e=>e.file));_>0&&se.push(`${ce.size} files`);let le=[];if(re>0&&le.push(`${re} passed`),_>0&&le.push(`${_} failed`),ie>0&&le.push(`${ie} skipped`),yO([`Test Files  ${ce.size} files`,`Tests       ${le.join(`, `)} (${te.length})`,`Time        ${(oe-ae).toFixed(0)}ms`].join(`
`),_>0?`log-error`:`log-success`),dO.textContent=_>0?`${_} failed`:`Done`,wO.length>0){CO.innerHTML=``;for(let e=0;e<wO.length;e++){let t=document.createElement(`option`);t.value=String(e),t.textContent=wO[e].label,CO.appendChild(t)}nk(0);let e=wO.reduce((e,t)=>e+t.trace.snapshots.length,0);vO.textContent=`${wO.length}`,vO.classList.add(`visible`),yO(`
[vcd] ${wO.length} trace(s), ${e} total snapshots`,`log-info`),xO(`waveform`)}}catch(e){yO(`[error] ${e.message}`,`log-error`),dO.textContent=`Error`}finally{lO.disabled=!1}}var dA=function(){let e=0,t=()=>{let t=++e;return()=>t===e},n=()=>{e++};return{begin:t,invalidate:n,async loadHash(e,r,i=wy){if(!e.startsWith(`#share=`))return n(),!1;let a=t(),o=await i(e);return a()?o?(r.onApply(o),!0):(r.onInvalid?.(),!1):!1}}}();function fA(e){let t=Ey[e];if(t){dA.invalidate(),dk(),lk(`Veryl.toml`,aO),lk(`celox.toml`,oO),lk(t.sourcePath,t.source),lk(`test/${e}.test.ts`,t.testbench),pk(`test/${e}.test.ts`),aA();return}let n=sO[e];if(!n)return;dA.invalidate();let r=p0(n.veryl)[0]??e.charAt(0).toUpperCase()+e.slice(1),i=e;dk(),lk(`Veryl.toml`,n.verylToml??aO),lk(`celox.toml`,n.celoxToml??oO),lk(`src/${r}.veryl`,n.veryl),lk(`test/${i}.test.ts`,n.testbench),pk(`test/${i}.test.ts`),aA()}function pA(){let e={};for(let[t,n]of sk)e[t]=n.model.getValue();let t={v:1,files:e};return ck&&Object.hasOwn(e,ck)&&(t.active=ck),pO.value&&pO.value!==`*`&&(t.target=pO.value),mO.value.trim()&&(t.args=mO.value),t}function mA(e){dk();for(let[t,n]of Object.entries(e.files))lk(t,n);let t=Object.keys(e.files)[0],n=e.active&&sk.has(e.active)?e.active:t;n?pk(n):mk(),pO.value=function(e,t){return e&&t.includes(e)?e:`*`}(e.target,[...pO.options].map(e=>e.value)),mO.value=e.args??``,fO.value=``,aA()}var hA=null;async function gA(){try{let e=dA.begin(),t=await Cy(pA());if(!e())return;let n=`${window.location.origin}${window.location.pathname}${t}`;window.history.replaceState(null,``,t);let r=!1;if(navigator.clipboard?.writeText)try{await navigator.clipboard.writeText(n),r=!0}catch{r=!1}uO.textContent=r?`Copied!`:`Link updated`,hA!==null&&window.clearTimeout(hA),hA=window.setTimeout(()=>{uO.textContent=`Share`,hA=null},1800),yO(r?`Shareable playground link copied to clipboard.`:`Updated the page URL with a shareable playground link.`,`log-info`)}catch(e){yO(`Could not create share link: ${e instanceof Error?e.message:String(e)}`,`log-error`)}}async function _A(e){await dA.loadHash(e,{onApply:mA,onInvalid:()=>{yO(`Ignoring invalid or truncated share link in URL.`,`log-error`)}})}var vA=new Set([...Object.keys(sO),...Object.keys(Ey)]);fO.addEventListener(`change`,()=>{fO.value&&(fA(fO.value),window.location.hash.startsWith(`#share=`)&&window.history.replaceState(null,``,`${window.location.pathname}${window.location.search}`))}),lO.addEventListener(`click`,uA),uO.addEventListener(`click`,()=>{gA()}),window.addEventListener(`hashchange`,()=>{_A(window.location.hash)}),document.addEventListener(`keydown`,e=>{(e.ctrlKey||e.metaKey)&&e.key===`Enter`&&!lO.disabled&&uA()});var yA=function(e,t){let n=new URLSearchParams(e).get(`example`);return n&&t.has(n)?n:null}(window.location.search,vA)??`adder`;fA(yA),fO.value=yA,window.location.hash.startsWith(`#share=`)&&_A(window.location.hash),oA(),function(){function e(t){if(typeof t==`string`)return t;if(!t||typeof t.messageText!=`string`)return``;let n=Array.isArray(t.next)?t.next.map(t=>e(t)).filter(Boolean).join(`
`):``;return n?`${t.messageText}
${n}`:t.messageText}globalThis.__CELOX_PLAYGROUND_TEST_API__={loadExample:fA,setFileContent(e,t){let n=uk(e);if(!n)throw Error(`File not found: ${e}`);n.model.setValue(t)},getModelMarkers(e){let t=uk(e);if(!t)throw Error(`File not found: ${e}`);return i.getModelMarkers({resource:t.model.uri}).map(e=>({code:typeof e.code==`object`?e.code.value:e.code,message:e.message,severity:e.severity,startLineNumber:e.startLineNumber,startColumn:e.startColumn,endLineNumber:e.endLineNumber,endColumn:e.endColumn}))},async getTypeScriptDiagnostics(t){let n=uk(t);if(!n)throw Error(`File not found: ${t}`);let i=await(await ik.getTypeScriptWorker())(n.model.uri),a=n.model.uri.toString(),[o,s,c]=await Promise.all([i.getSemanticDiagnostics(a),i.getSyntacticDiagnostics(a),i.getSuggestionDiagnostics(a)]);return[...o,...s,...c].map(t=>{let i=typeof t.start==`number`?t.start:0,a=typeof t.length==`number`?t.length:0,o=n.model.getPositionAt(i),s=n.model.getPositionAt(i+a);return{code:t.code,message:e(t.messageText),severity:r.Error,startLineNumber:o.lineNumber,startColumn:o.column,endLineNumber:s.lineNumber,endColumn:s.column}})},getStatusText(){return dO.textContent??``}}}(),async function(){try{await sA.ready,cA=!0,dO.textContent=`Ready`,lO.disabled=!1,oA()}catch(e){dO.textContent=`Failed`,yO(`[error] Failed to load WASM: ${e.message}`,`log-error`)}}();