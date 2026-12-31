const __vite__mapDeps=(i,m=__vite__mapDeps,d=(m.f||(m.f=["assets/freemarker2-Bf3f6YnD.js","assets/editor.api-COc04mSV.js","assets/editor-tbFMNpCN.css","assets/handlebars-CcWNDO6j.js","assets/html-CsOsdYiq.js","assets/javascript-DS8uVmM6.js","assets/typescript-C62TI7GB.js","assets/liquid-ifDS2x9G.js","assets/mdx-C0-QAkH3.js","assets/python-DIyzAYNS.js","assets/razor-8dcufk_L.js","assets/typescript-BmMKbpGz.js","assets/xml-pt25-HDV.js","assets/yaml-BI_CPO5a.js","assets/cssMode-BtQ_v--S.js","assets/workers-D2hql679.js","assets/toggleHighContrast-DFC0ygPt.js","assets/toggleHighContrast-ByPUNj4h.css","assets/lspLanguageFeatures-z6HOyHk9.js","assets/htmlMode-DZJuvCqc.js","assets/jsonMode-6iBB6DJ-.js","assets/celox-wasm-loader-UQbz3Vnw.js","assets/rolldown-runtime-9C0vUP4u.js"])))=>i.map(i=>d[i]);
import{i as e,t}from"./rolldown-runtime-9C0vUP4u.js";import{a as n,n as r,o as i,r as a,s as o,t as s}from"./editor.api-COc04mSV.js";import{t as c}from"./toggleHighContrast-DFC0ygPt.js";import{r as l,t as u}from"./register-B8_fZX0A.js";(function(){let e=document.createElement(`link`).relList;if(e&&e.supports&&e.supports(`modulepreload`))return;for(let e of document.querySelectorAll(`link[rel="modulepreload"]`))t(e);new MutationObserver(e=>{for(let n of e)if(n.type===`childList`)for(let e of n.addedNodes)e.tagName===`LINK`&&e.rel===`modulepreload`&&t(e)}).observe(document,{childList:!0,subtree:!0});function t(e){var t;if(e.ep)return;e.ep=!0;let n=(t={},e.integrity&&(t.integrity=e.integrity),e.referrerPolicy&&(t.referrerPolicy=e.referrerPolicy),t.credentials=e.crossOrigin===`use-credentials`?`include`:e.crossOrigin===`anonymous`?`omit`:`same-origin`,t);fetch(e.href,n)}})();var d=e=>String(e);d.open=d.close=``;var f=()=>d,p=`\x1B[39m`,m=`\x1B[49m`,h=(e,t,n,r,i)=>{let a=``,o=0;do a+=e.substring(o,r)+n,o=r+i,r=e.indexOf(t,o);while(~r);return a+e.substring(o)},g=(e,t,n=e,r=e.length)=>{let i=t.length,a=a=>{let o=a+``,s=o.indexOf(t,r);return~s?e+h(o,t,n,s,i)+t:e+o+t};return a.open=e,a.close=t,a},_=(e,t)=>g(e,t,e,5),ee=e=>{let t=e.charCodeAt(0)===35?e.slice(1):e,n=parseInt(t,16)||0;return t.length<6?`${(n>>8&15)*17};${(n>>4&15)*17};${(n&15)*17}`:`${n>>16&255};${n>>8&255};${n&255}`};function v(e){let t=e?g:f;return{isColorSupported:e,reset:t(`\x1B[0m`,`\x1B[0m`),bold:t(`\x1B[1m`,`\x1B[22m`,`\x1B[22m\x1B[1m`),dim:t(`\x1B[2m`,`\x1B[22m`,`\x1B[22m\x1B[2m`),italic:t(`\x1B[3m`,`\x1B[23m`),underline:t(`\x1B[4m`,`\x1B[24m`),inverse:t(`\x1B[7m`,`\x1B[27m`),hidden:t(`\x1B[8m`,`\x1B[28m`),strikethrough:t(`\x1B[9m`,`\x1B[29m`),black:t(`\x1B[30m`,p),red:t(`\x1B[31m`,p),green:t(`\x1B[32m`,p),yellow:t(`\x1B[33m`,p),blue:t(`\x1B[34m`,p),magenta:t(`\x1B[35m`,p),cyan:t(`\x1B[36m`,p),white:t(`\x1B[37m`,p),gray:t(`\x1B[90m`,p),bgBlack:t(`\x1B[40m`,m),bgRed:t(`\x1B[41m`,m),bgGreen:t(`\x1B[42m`,m),bgYellow:t(`\x1B[43m`,m),bgBlue:t(`\x1B[44m`,m),bgMagenta:t(`\x1B[45m`,m),bgCyan:t(`\x1B[46m`,m),bgWhite:t(`\x1B[47m`,m),blackBright:t(`\x1B[90m`,p),redBright:t(`\x1B[91m`,p),greenBright:t(`\x1B[92m`,p),yellowBright:t(`\x1B[93m`,p),blueBright:t(`\x1B[94m`,p),magentaBright:t(`\x1B[95m`,p),cyanBright:t(`\x1B[96m`,p),whiteBright:t(`\x1B[97m`,p),bgBlackBright:t(`\x1B[100m`,m),bgRedBright:t(`\x1B[101m`,m),bgGreenBright:t(`\x1B[102m`,m),bgYellowBright:t(`\x1B[103m`,m),bgBlueBright:t(`\x1B[104m`,m),bgMagentaBright:t(`\x1B[105m`,m),bgCyanBright:t(`\x1B[106m`,m),bgWhiteBright:t(`\x1B[107m`,m),rgb:e?(e,t,n)=>_(`[38;2;${e};${t};${n}m`,p):f,bgRgb:e?(e,t,n)=>_(`[48;2;${e};${t};${n}m`,m):f,hex:e?e=>_(`[38;2;${ee(e)}m`,p):f,bgHex:e?e=>_(`[48;2;${ee(e)}m`,m):f}}function te(){let e=typeof process<`u`?process:void 0,t=e?.env||{},n=t.FORCE_TTY!==`false`,r=e?.argv||[];return!(`NO_COLOR`in t||r.includes(`--no-color`))&&(`FORCE_COLOR`in t||r.includes(`--color`)||e?.platform===`win32`||n&&t.TERM!==`dumb`||`CI`in t)||typeof window<`u`&&!!window.chrome}var y=function({force:e}={}){return v(e||te())}();function ne(e,t){return t.forEach(function(t){t&&typeof t!=`string`&&!Array.isArray(t)&&Object.keys(t).forEach(function(n){if(n!=="default"&&!(n in e)){var r=Object.getOwnPropertyDescriptor(t,n);Object.defineProperty(e,n,r.get?r:{enumerable:!0,get:function(){return t[n]}})}})}),Object.freeze(e)}function re(e,t){let n=Object.keys(e),r=t===null?n:n.sort(t);if(Object.getOwnPropertySymbols)for(let t of Object.getOwnPropertySymbols(e))Object.getOwnPropertyDescriptor(e,t).enumerable&&r.push(t);return r}function ie(e,t,n,r,i,a,o=`: `,s){let c=``,l=0,u=e.next();if(!u.done){c+=t.spacingOuter;let d=n+t.indent;for(;!u.done;){if(c+=d,l++===t.maxWidth){c+=typeof s==`number`?`…(${s-l+1})`:`…`;break}let n=a(u.value[0],t,d,r,i),f=a(u.value[1],t,d,r,i);c+=n+o+f,(u=e.next()).done?t.min||(c+=`,`):c+=`,${t.spacingInner}`}c+=t.spacingOuter+n}return c}function ae(e,t,n,r,i,a,o){let s=``,c=0,l=e.next();if(!l.done){s+=t.spacingOuter;let u=n+t.indent;for(;!l.done;){if(s+=u,c++===t.maxWidth){s+=typeof o==`number`?`…(${o-c+1})`:`…`;break}s+=a(l.value,t,u,r,i),(l=e.next()).done?t.min||(s+=`,`):s+=`,${t.spacingInner}`}s+=t.spacingOuter+n}return s}function oe(e,t,n,r,i,a){let o=``;e=e instanceof ArrayBuffer?new DataView(e):e;let s=e=>e instanceof DataView,c=s(e)?e.byteLength:e.length;if(c>0){o+=t.spacingOuter;let l=n+t.indent;for(let n=0;n<c;n++){if(o+=l,n===t.maxWidth){o+=`…(${c-n})`;break}(s(e)||n in e)&&(o+=a(s(e)?e.getInt8(n):e[n],t,l,r,i)),n<c-1?o+=`,${t.spacingInner}`:t.min||(o+=`,`)}o+=t.spacingOuter+n}return o}function se(e,t,n,r,i,a,o=t.compareKeys){let s=``,c=re(e,o);if(c.length>0){s+=t.spacingOuter;let o=n+t.indent;for(let n=0;n<c.length;n++){if(s+=o,n===t.maxWidth){s+=`…(${c.length-n})`;break}let l=c[n],u=!t.quoteKeys&&le(l)?l:a(l,t,o,r,i),d=a(e[l],t,o,r,i);s+=`${u}: ${d}`,n<c.length-1?s+=`,${t.spacingInner}`:t.min||(s+=`,`)}s+=t.spacingOuter+n}return s}var ce=/^[a-z_]\w*$/i;function le(e){return typeof e==`string`&&e!==`__proto__`&&ce.test(e)}var ue=typeof Symbol==`function`&&Symbol.for?Symbol.for(`jest.asymmetricMatcher`):1267621,de=` `,fe={serialize:(e,t,n,r,i,a)=>{let o=e.toString();if(o===`ArrayContaining`||o===`ArrayNotContaining`)return++r>t.maxDepth?`[${o}]`:`${o+de}[${oe(e.sample,t,n,r,i,a)}]`;if(o===`ObjectContaining`||o===`ObjectNotContaining`)return++r>t.maxDepth?`[${o}]`:`${o+de}{${se(e.sample,t,n,r,i,a)}}`;if(o===`StringMatching`||o===`StringNotMatching`||o===`StringContaining`||o===`StringNotContaining`)return o+de+a(e.sample,t,n,r,i);if(typeof e.toAsymmetricMatcher!=`function`)throw TypeError(`Asymmetric matcher ${e.constructor.name} does not implement toAsymmetricMatcher()`);return e.toAsymmetricMatcher().replaceAll(`
`,`
${n}`)},test:e=>e&&e.$$typeof===ue},pe=` `,me=new Set([`DOMStringMap`,`NamedNodeMap`]),he=/^(?:HTML\w*Collection|NodeList)$/,ge={serialize:(e,t,n,r,i,a)=>{let o=e.constructor.name;return++r>t.maxDepth?`[${o}]`:(t.min?``:o+pe)+(me.has(o)?`{${se(e.constructor.name===`NamedNodeMap`?[...e].reduce((e,t)=>(e[t.name]=t.value,e),{}):{...e},t,n,r,i,a)}}`:`[${oe([...e],t,n,r,i,a)}]`)},test:e=>{var t;return e&&e.constructor&&!!e.constructor.name&&(t=e.constructor.name,me.has(t)||he.test(t))}};function _e(e){return e.replaceAll(`<`,`&lt;`).replaceAll(`>`,`&gt;`)}function ve(e,t,n,r,i,a,o){let s=r+n.indent,c=n.colors;return e.map(e=>{let l=t[e];if(typeof l==`string`&&l[0]===`_`&&l.startsWith(`__vitest_`)&&/__vitest_\d+__/.test(l))return``;let u=o(l,n,s,i,a);return typeof l!=`string`&&(u.includes(`
`)&&(u=n.spacingOuter+s+u+n.spacingOuter+r),u=`{${u}}`),`${n.spacingInner+r+c.prop.open+e+c.prop.close}=${c.value.open}${u}${c.value.close}`}).join(``)}function ye(e,t,n,r,i,a){return e.map(e=>t.spacingOuter+n+(typeof e==`string`?be(e,t):a(e,t,n,r,i))).join(``)}function be(e,t){let n=t.colors.content;return n.open+_e(e)+n.close}function xe(e,t,n,r,i){let a=r.colors.tag;return`${a.open}<${e}${t&&a.close+t+r.spacingOuter+i+a.open}${n?`>${a.close}${n}${r.spacingOuter}${i}${a.open}</${e}`:`${t&&!r.min?``:` `}/`}>${a.close}`}function Se(e,t){let n=t.colors.tag;return`${n.open}<${e}${n.close} …${n.open} />${n.close}`}var Ce=1,we=3,Te=8,Ee=11,et=/^(?:(?:HTML|SVG)\w*)?Element$/;function tt(e){let t=e.constructor.name,{nodeType:n,tagName:r}=e,i=typeof r==`string`&&r.includes(`-`)||function(e){try{return typeof e.hasAttribute==`function`&&e.hasAttribute(`is`)}catch{return!1}}(e);return n===Ce&&(et.test(t)||i)||n===we&&t===`Text`||n===Te&&t===`Comment`||n===Ee&&t===`DocumentFragment`}var nt=e=>e?.constructor?.name&&tt(e);function rt(e){return e.nodeType===Ee}function it(e,t){let n=e.filter(e=>e.nodeType!==we||(e.data||``).trim().length>0);return t&&(n=n.filter(t)),n}function at(e,t,n,r,i,a,o){if(e.nodeType===we)return be(e.data,t);if(e.nodeType===Te)return function(e,t){let n=t.colors.comment;return`${n.open}<!--${_e(e)}-->${n.close}`}(e.data,t);let s=rt(e)?`DocumentFragment`:e.tagName.toLowerCase();if(++r>t.maxDepth)return Se(s,t);let c=Array.prototype.slice.call(e.childNodes||e.children),l=rt(e)||!e.shadowRoot?[]:Array.prototype.slice.call(e.shadowRoot.children),u=o?it(c,o):c,d=o?it(l,o):l;return xe(s,ve(rt(e)?[]:Array.from(e.attributes,e=>e.name).sort(),rt(e)?{}:[...e.attributes].reduce((e,t)=>(e[t.name]=t.value,e),{}),t,n+t.indent,r,i,a),(d.length>0?function(e,t,n,r,i,a){return t.printShadowRoot===!1?``:[`${t.spacingOuter+n}#shadow-root`,ye(e,t,n+t.indent,r,i,a)].join(``)}(d,t,n+t.indent,r,i,a):``)+ye(u,t,n+t.indent,r,i,a),t,n)}var ot={serialize:(e,t,n,r,i,a)=>at(e,t,n,r,i,a),test:nt},st=`@@__IMMUTABLE_ITERABLE__@@`,ct=`@@__IMMUTABLE_LIST__@@`,lt=`@@__IMMUTABLE_KEYED__@@`,ut=`@@__IMMUTABLE_MAP__@@`,dt=`@@__IMMUTABLE_ORDERED__@@`,ft=`@@__IMMUTABLE_RECORD__@@`,pt=`@@__IMMUTABLE_SEQ__@@`,mt=`@@__IMMUTABLE_SET__@@`,ht=`@@__IMMUTABLE_STACK__@@`,gt=e=>`Immutable.${e}`,_t=e=>`[${e}]`,vt=` `,yt=`…`;function bt(e){let t=0;return{next(){if(t<e._keys.length){let n=e._keys[t++];return{done:!1,value:[n,e.get(n)]}}return{done:!0,value:void 0}}}}function xt(e,t,n,r,i,a){let o=gt(`Seq`);return++r>t.maxDepth?_t(o):e[lt]?`${o+vt}{${e._iter||e._object?ie(e.entries(),t,n,r,i,a):yt}}`:`${o+vt}[${e._iter||e._array||e._collection||e._iterable?ae(e.values(),t,n,r,i,a):yt}]`}function St(e,t,n,r,i,a,o){return++r>t.maxDepth?_t(gt(o)):`${gt(o)+vt}[${ae(e.values(),t,n,r,i,a)}]`}var Ct={serialize:(e,t,n,r,i,a)=>e[ut]?function(e,t,n,r,i,a,o){return++r>t.maxDepth?_t(gt(o)):`${gt(o)+vt}{${ie(e.entries(),t,n,r,i,a)}}`}(e,t,n,r,i,a,e[dt]?`OrderedMap`:`Map`):e[ct]?St(e,t,n,r,i,a,`List`):e[mt]?St(e,t,n,r,i,a,e[dt]?`OrderedSet`:`Set`):e[ht]?St(e,t,n,r,i,a,`Stack`):e[pt]?xt(e,t,n,r,i,a):function(e,t,n,r,i,a){let o=gt(e._name||`Record`);return++r>t.maxDepth?_t(o):`${o+vt}{${ie(bt(e),t,n,r,i,a)}}`}(e,t,n,r,i,a),test:e=>e&&(e[st]===!0||e[ft]===!0)};function wt(e){return e&&e.__esModule&&Object.prototype.hasOwnProperty.call(e,`default`)?e.default:e}var Tt={exports:{}},b={},Et,en,tn=(en||(en=1,Tt.exports=function(){if(Et)return b;Et=1;var e=Symbol.for(`react.transitional.element`),t=Symbol.for(`react.portal`),n=Symbol.for(`react.fragment`),r=Symbol.for(`react.strict_mode`),i=Symbol.for(`react.profiler`),a=Symbol.for(`react.consumer`),o=Symbol.for(`react.context`),s=Symbol.for(`react.forward_ref`),c=Symbol.for(`react.suspense`),l=Symbol.for(`react.suspense_list`),u=Symbol.for(`react.memo`),d=Symbol.for(`react.lazy`),f=Symbol.for(`react.view_transition`),p=Symbol.for(`react.client.reference`);function m(p){if(typeof p==`object`&&p){var m=p.$$typeof;switch(m){case e:switch(p=p.type){case n:case i:case r:case c:case l:case f:return p;default:switch(p&&=p.$$typeof){case o:case s:case d:case u:case a:return p;default:return m}}case t:return m}}}return b.ContextConsumer=a,b.ContextProvider=o,b.Element=e,b.ForwardRef=s,b.Fragment=n,b.Lazy=d,b.Memo=u,b.Portal=t,b.Profiler=i,b.StrictMode=r,b.Suspense=c,b.SuspenseList=l,b.isContextConsumer=function(e){return m(e)===a},b.isContextProvider=function(e){return m(e)===o},b.isElement=function(t){return typeof t==`object`&&!!t&&t.$$typeof===e},b.isForwardRef=function(e){return m(e)===s},b.isFragment=function(e){return m(e)===n},b.isLazy=function(e){return m(e)===d},b.isMemo=function(e){return m(e)===u},b.isPortal=function(e){return m(e)===t},b.isProfiler=function(e){return m(e)===i},b.isStrictMode=function(e){return m(e)===r},b.isSuspense=function(e){return m(e)===c},b.isSuspenseList=function(e){return m(e)===l},b.isValidElementType=function(e){return!!(typeof e==`string`||typeof e==`function`||e===n||e===i||e===r||e===c||e===l||e===f||typeof e==`object`&&e&&(e.$$typeof===d||e.$$typeof===u||e.$$typeof===o||e.$$typeof===a||e.$$typeof===s||e.$$typeof===p||e.getModuleId!==void 0))},b.typeOf=m,b}()),Tt.exports),nn=ne({__proto__:null,default:wt(tn)},[tn]),rn={exports:{}},x={},an,on,sn=(on||(on=1,rn.exports=function(){if(an)return x;an=1;var e=Symbol.for(`react.element`),t=Symbol.for(`react.portal`),n=Symbol.for(`react.fragment`),r=Symbol.for(`react.strict_mode`),i=Symbol.for(`react.profiler`),a=Symbol.for(`react.provider`),o=Symbol.for(`react.context`),s=Symbol.for(`react.server_context`),c=Symbol.for(`react.forward_ref`),l=Symbol.for(`react.suspense`),u=Symbol.for(`react.suspense_list`),d=Symbol.for(`react.memo`),f=Symbol.for(`react.lazy`),p=Symbol.for(`react.offscreen`),m=Symbol.for(`react.module.reference`);function h(p){if(typeof p==`object`&&p){var m=p.$$typeof;switch(m){case e:switch(p=p.type){case n:case i:case r:case l:case u:return p;default:switch(p&&=p.$$typeof){case s:case o:case c:case f:case d:case a:return p;default:return m}}case t:return m}}}return x.ContextConsumer=o,x.ContextProvider=a,x.Element=e,x.ForwardRef=c,x.Fragment=n,x.Lazy=f,x.Memo=d,x.Portal=t,x.Profiler=i,x.StrictMode=r,x.Suspense=l,x.SuspenseList=u,x.isAsyncMode=function(){return!1},x.isConcurrentMode=function(){return!1},x.isContextConsumer=function(e){return h(e)===o},x.isContextProvider=function(e){return h(e)===a},x.isElement=function(t){return typeof t==`object`&&!!t&&t.$$typeof===e},x.isForwardRef=function(e){return h(e)===c},x.isFragment=function(e){return h(e)===n},x.isLazy=function(e){return h(e)===f},x.isMemo=function(e){return h(e)===d},x.isPortal=function(e){return h(e)===t},x.isProfiler=function(e){return h(e)===i},x.isStrictMode=function(e){return h(e)===r},x.isSuspense=function(e){return h(e)===l},x.isSuspenseList=function(e){return h(e)===u},x.isValidElementType=function(e){return!!(typeof e==`string`||typeof e==`function`||e===n||e===i||e===r||e===l||e===u||e===p||typeof e==`object`&&e&&(e.$$typeof===f||e.$$typeof===d||e.$$typeof===a||e.$$typeof===o||e.$$typeof===c||e.$$typeof===m||e.getModuleId!==void 0))},x.typeOf=h,x}()),rn.exports),cn=ne({__proto__:null,default:wt(sn)},[sn]),ln=Object.fromEntries([`isAsyncMode`,`isConcurrentMode`,`isContextConsumer`,`isContextProvider`,`isElement`,`isForwardRef`,`isFragment`,`isLazy`,`isMemo`,`isPortal`,`isProfiler`,`isStrictMode`,`isSuspense`,`isSuspenseList`,`isValidElementType`].map(e=>[e,t=>cn[e](t)||nn[e](t)]));function un(e,t=[]){if(Array.isArray(e))for(let n of e)un(n,t);else e!=null&&e!==!1&&e!==``&&t.push(e);return t}function dn(e){let t=e.type;if(typeof t==`string`)return t;if(typeof t==`function`)return t.displayName||t.name||`Unknown`;if(ln.isFragment(e))return`React.Fragment`;if(ln.isSuspense(e))return`React.Suspense`;if(typeof t==`object`&&t){if(ln.isContextProvider(e))return`Context.Provider`;if(ln.isContextConsumer(e))return`Context.Consumer`;if(ln.isForwardRef(e)){if(t.displayName)return t.displayName;let e=t.render.displayName||t.render.name||``;return e===``?`ForwardRef`:`ForwardRef(${e})`}if(ln.isMemo(e)){let e=t.displayName||t.type.displayName||t.type.name||``;return e===``?`Memo`:`Memo(${e})`}}return`UNDEFINED`}var fn={serialize:(e,t,n,r,i,a)=>++r>t.maxDepth?Se(dn(e),t):xe(dn(e),ve(function(e){let{props:t}=e;return Object.keys(t).filter(e=>e!==`children`&&t[e]!==void 0).sort()}(e),e.props,t,n+t.indent,r,i,a),ye(un(e.props.children),t,n+t.indent,r,i,a),t,n),test:e=>e!=null&&ln.isElement(e)},pn=typeof Symbol==`function`&&Symbol.for?Symbol.for(`react.test.json`):0xea71357,mn={serialize:(e,t,n,r,i,a)=>++r>t.maxDepth?Se(e.type,t):xe(e.type,e.props?ve(function(e){let{props:t}=e;return t?Object.keys(t).filter(e=>t[e]!==void 0).sort():[]}(e),e.props,t,n+t.indent,r,i,a):``,e.children?ye(e.children,t,n+t.indent,r,i,a):``,t,n),test:e=>e&&e.$$typeof===pn},hn=Object.prototype.toString,gn=Date.prototype.toISOString,_n=Error.prototype.toString,vn=RegExp.prototype.toString;function yn(e){return typeof e.constructor==`function`&&e.constructor.name||`Object`}var bn=/^Symbol\((.*)\)(.*)$/,xn=/\n/g,Sn=class extends Error{constructor(e,t){super(e),this.stack=t,this.name=this.constructor.name}};function Cn(e){return e===`[object Array]`||e===`[object ArrayBuffer]`||e===`[object DataView]`||e===`[object Float32Array]`||e===`[object Float64Array]`||e===`[object Int8Array]`||e===`[object Int16Array]`||e===`[object Int32Array]`||e===`[object Uint8Array]`||e===`[object Uint8ClampedArray]`||e===`[object Uint16Array]`||e===`[object Uint32Array]`}function wn(e,t){return t?`[Function ${e.name||`anonymous`}]`:`[Function]`}function Tn(e){return Symbol.prototype.toString.call(e).replace(bn,`Symbol($1)`)}function En(e){return`[${_n.call(e)}]`}function er(e,t,n,r,i){if(e===!0||e===!1)return`${e}`;if(e===void 0)return`undefined`;if(e===null)return`null`;let a=typeof e;if(a===`number`)return Object.is(e,-0)?`-0`:String(e);if(a===`bigint`)return function(e){return String(`${e}n`)}(e);if(a===`string`){let t=i?`'`:`"`;if(r){let n=i?/['\\]/g:/["\\]/g;return`${t}${e.replaceAll(n,`\\$&`)}${t}`}return`${t}${e}${t}`}if(a===`function`)return wn(e,t);if(a===`symbol`)return Tn(e);let o=hn.call(e);return o===`[object WeakMap]`?`WeakMap {}`:o===`[object WeakSet]`?`WeakSet {}`:o===`[object Function]`||o===`[object GeneratorFunction]`?wn(e,t):o===`[object Symbol]`?Tn(e):o===`[object Date]`?Number.isNaN(+e)?`Date { NaN }`:gn.call(e):o===`[object Error]`?En(e):o===`[object RegExp]`?n?vn.call(e).replaceAll(/[$()*+.?[\\\]^{|}]/g,`\\$&`):vn.call(e):e instanceof Error?En(e):null}function tr(e,t,n,r,i,a){if(i.includes(e))return`[Circular]`;(i=[...i]).push(e);let o=++r>t.maxDepth,s=t.min;if(t.callToJSON&&!o&&e.toJSON&&typeof e.toJSON==`function`&&!a)return or(e.toJSON(),t,n,r,i,!0);let c=hn.call(e);return c===`[object Arguments]`?o?`[Arguments]`:`${s?``:`Arguments `}[${oe(e,t,n,r,i,or)}]`:Cn(c)?o?`[${e.constructor.name}]`:`${!t.printBasicPrototype&&e.constructor.name===`Array`?``:`${e.constructor.name} `}[${oe(e,t,n,r,i,or)}]`:c===`[object Map]`?o?`[Map]`:`Map {${ie(e.entries(),t,n,r,i,or,` => `,e.size)}}`:c===`[object Set]`?o?`[Set]`:`Set {${ae(e.values(),t,n,r,i,or,e.size)}}`:o||function(e){return typeof window<`u`&&e===window}(e)?`[${yn(e)}]`:`${!t.printBasicPrototype&&yn(e)===`Object`?``:`${yn(e)} `}{${se(e,t,n,r,i,or)}}`}var nr={test:e=>e&&e instanceof Error,serialize(e,t,n,r,i,a){if(i.includes(e))return`[Circular]`;i=[...i,e];let o=++r>t.maxDepth,{message:s,cause:c,...l}=e,u={message:s,...c===void 0?{}:{cause:c},...e instanceof AggregateError?{errors:e.errors}:{},...l},d=e.name===`Error`?yn(e):e.name;return o?`[${d}]`:`${d} {${se(u,t,n,r,i,a,null)}}`}};function rr(e){return e.serialize!=null}function ir(e,t,n,r,i,a){let o;try{o=rr(e)?e.serialize(t,n,r,i,a,or):e.print(t,e=>or(e,n,r,i,a),e=>{let t=r+n.indent;return t+e.replaceAll(xn,`
${t}`)},{edgeSpacing:n.spacingOuter,min:n.min,spacing:n.spacingInner},n.colors)}catch(e){throw new Sn(e.message,e.stack)}if(typeof o!=`string`)throw TypeError(`pretty-format: Plugin must return type "string" but instead returned "${typeof o}".`);return o}function ar(e,t){for(let n of e)try{if(n.test(t))return n}catch(e){throw new Sn(e.message,e.stack)}return null}function or(e,t,n,r,i,a){let o,s=ar(t.plugins,e);if(s!==null)o=ir(s,e,t,n,r,i);else{let s=er(e,t.printFunctionName,t.escapeRegex,t.escapeString,t.singleQuote);o=s===null?tr(e,t,n,r,i,a):s}return t._outputLengthPerDepth[r]??=0,t._outputLengthPerDepth[r]+=o.length,t._outputLengthPerDepth[r]>t.maxOutputLength&&(t.maxDepth=0),o}var sr={comment:`gray`,content:`reset`,prop:`yellow`,tag:`cyan`,value:`green`},cr=Object.keys(sr),lr={callToJSON:!0,compareKeys:void 0,escapeRegex:!1,escapeString:!0,highlight:!1,indent:2,maxDepth:1/0,maxOutputLength:1e6,maxWidth:1/0,min:!1,plugins:[],printBasicPrototype:!0,printFunctionName:!0,printShadowRoot:!0,theme:sr,singleQuote:!1,quoteKeys:!0,spacingInner:`
`,spacingOuter:`
`};function ur(e){for(let t of Object.keys(e))if(!Object.hasOwn(lr,t))throw Error(`pretty-format: Unknown option "${t}".`);if(e.min&&e.indent!==void 0&&e.indent!==0)throw Error(`pretty-format: Options "min" and "indent" cannot be used together.`)}function dr(){return cr.reduce((e,t)=>{let n=sr[t],r=n&&y[n];if(r&&typeof r.close==`string`&&typeof r.open==`string`)e[t]=r;else throw Error(`pretty-format: Option "theme" has a key "${t}" whose value "${n}" is undefined in ansi-styles.`);return e},Object.create(null))}function fr(e){return{callToJSON:e?.callToJSON??lr.callToJSON,colors:e?.highlight?dr():cr.reduce((e,t)=>(e[t]={close:``,open:``},e),Object.create(null)),compareKeys:typeof e?.compareKeys==`function`||e?.compareKeys===null?e.compareKeys:lr.compareKeys,escapeRegex:function(e){return e?.escapeRegex??lr.escapeRegex}(e),escapeString:function(e){return e?.escapeString??lr.escapeString}(e),indent:e?.min?``:function(e){return Array.from({length:e+1}).join(` `)}(e?.indent??lr.indent),maxDepth:e?.maxDepth??lr.maxDepth,maxWidth:e?.maxWidth??lr.maxWidth,min:e?.min??lr.min,plugins:e?.plugins??lr.plugins,printBasicPrototype:e?.printBasicPrototype??!e?.min,printFunctionName:function(e){return e?.printFunctionName??lr.printFunctionName}(e),printShadowRoot:e?.printShadowRoot??!0,spacingInner:e?.spacingInner??(e?.min?` `:`
`),spacingOuter:e?.spacingOuter??(e?.min?``:`
`),singleQuote:e?.singleQuote??lr.singleQuote,quoteKeys:e?.quoteKeys??lr.quoteKeys,maxOutputLength:e?.maxOutputLength??lr.maxOutputLength,_outputLengthPerDepth:[]}}function pr(e,t){t&&ur(t);let n=fr(t),r=ar(n.plugins,e);if(r!==null)return ir(r,e,n,``,0,[]);let i=er(e,n.printFunctionName,n.escapeRegex,n.escapeString,n.singleQuote);return i===null?tr(e,n,``,0,[]):i}var mr={AsymmetricMatcher:fe,DOMCollection:ge,DOMElement:ot,Immutable:Ct,ReactElement:fn,ReactTestComponent:mn,Error:nr},{AsymmetricMatcher:hr,DOMCollection:gr,DOMElement:_r,Immutable:vr,ReactElement:yr,ReactTestComponent:br}=mr,xr=[br,yr,_r,gr,vr,hr];function Sr(e,t=10,{maxLength:n,filterNode:r,...i}={}){let a=n??1e4,o,s=typeof r==`string`?Cr(r):r,c=s?[br,yr,function(e){return{test:nt,serialize:(t,n,r,i,a,o)=>at(t,n,r,i,a,o,e)}}(s),gr,vr,hr]:xr;try{o=pr(e,{maxDepth:t,escapeString:!1,plugins:c,...i})}catch{o=pr(e,{callToJSON:!1,maxDepth:t,escapeString:!1,plugins:c,...i})}return o.length>=a&&t>1?Sr(e,Math.floor(Math.min(t,2**53-1)/2),{maxLength:n,filterNode:r,...i}):o}function Cr(e){return t=>{if(t.nodeType===8)return!1;if(t.nodeType===1&&t.matches)try{return!t.matches(e)}catch{}return!0}}function wr(e,t){let{truncate:n,multiline:r,...i}=t??{},a={singleQuote:!0,quoteKeys:!1,min:!0,spacingInner:` `,spacingOuter:` `,printBasicPrototype:!1,compareKeys:null,...r?{min:!1,spacingInner:void 0,spacingOuter:void 0}:{}},o=n??0,s=Sr(e,void 0,{...a,...i,maxLength:o||void 0});if(o===0||s.length<=o)return s;let c=Object.prototype.toString.call(e);if(typeof e==`string`){let e=o-1;return e>0&&function(e){return e>=`\ud800`&&e<=`\udbff`}(s[e-1])&&--e,`'${s.slice(1,e)}…'`}return c===`[object Array]`||c===`[object Object]`||c===`[object Set]`||c===`[object Map]`?function(e,t,n){function r(t){return Sr(e,void 0,{...n,maxWidth:t})}return r(Tr(0,t,e=>r(e).length<=t))}(e,o,{...a,...i,maxDepth:1}):Sr(e,void 0,{...a,...i,maxDepth:0})}function Tr(e,t,n){for(;e+1<t;){let r=Math.floor((e+t)/2);n(r)?e=r:t=r}return e}function Er(e,t,n){let r=typeof e;if(!n.includes(r))throw TypeError(`${t} value must be ${n.join(` or `)}, received "${r}"`)}function ei(e){return typeof e==`object`&&!!e&&!Array.isArray(e)}function ti(e){return Object.prototype.toString.apply(e).slice(8,-1)}function ni(e){let t=new Set;return e===Object.prototype||e===Function.prototype||e===RegExp.prototype?[]:(function(e,t){let n=typeof t==`function`?t:e=>t.add(e);Object.getOwnPropertyNames(e).forEach(n),Object.getOwnPropertySymbols(e).forEach(n)}(e,t),Array.from(t))}var ri={forceWritable:!1};function ii(e,t=ri){return ai(e,new WeakMap,t)}function ai(e,t,n=ri){let r,i;if(t.has(e))return t.get(e);if(Array.isArray(e)){for(i=Array.from({length:r=e.length}),t.set(e,i);r--;)i[r]=ai(e[r],t,n);return i}if(Object.prototype.toString.call(e)===`[object Object]`){i=Object.create(Object.getPrototypeOf(e)),t.set(e,i);let r=ni(e);for(let a of r){let r=Object.getOwnPropertyDescriptor(e,a);if(!r)continue;let o=ai(e[a],t,n);n.forceWritable?Object.defineProperty(i,a,{enumerable:r.enumerable,configurable:!0,writable:!0,value:o}):`get`in r?Object.defineProperty(i,a,{...r,get(){return o}}):Object.defineProperty(i,a,{...r,value:o})}return i}return e}function oi(){}function si(e){let t=e%10,n=e%100;return t===1&&n!==11?`${e}st`:t===2&&n!==12?`${e}nd`:t===3&&n!==13?`${e}rd`:`${e}th`}var ci=class{0;1;constructor(e,t){this[0]=e,this[1]=t}};function li(e,t){if(!e||!t||e.charAt(0)!==t.charAt(0))return 0;let n=0,r=Math.min(e.length,t.length),i=r,a=0;for(;n<i;)e.substring(a,i)===t.substring(a,i)?a=n=i:r=i,i=Math.floor((r-n)/2+n);return i}function ui(e,t){if(!e||!t||e.charAt(e.length-1)!==t.charAt(t.length-1))return 0;let n=0,r=Math.min(e.length,t.length),i=r,a=0;for(;n<i;)e.substring(e.length-i,e.length-a)===t.substring(t.length-i,t.length-a)?a=n=i:r=i,i=Math.floor((r-n)/2+n);return i}function di(e,t){let n=e.length,r=t.length;if(n===0||r===0)return 0;n>r?e=e.substring(n-r):n<r&&(t=t.substring(0,n));let i=Math.min(n,r);if(e===t)return i;let a=0,o=1;for(;;){let n=e.substring(i-o),r=t.indexOf(n);if(r===-1)return a;o+=r,(r===0||e.substring(i-o)===t.substring(0,o))&&(a=o,o++)}}function fi(e){let t=!1,n=[],r=0,i=null,a=0,o=0,s=0,c=0,l=0;for(;a<e.length;)e[a][0]===0?(n[r++]=a,o=c,s=l,l=c=0,i=e[a][1]):(e[a][0]===1?c+=e[a][1].length:l+=e[a][1].length,i&&i.length<=Math.max(o,s)&&i.length<=Math.max(c,l)&&(e.splice(n[r-1],0,new ci(-1,i)),e[n[r-1]+1][0]=1,r--,r--,a=r>0?n[r-1]:-1,l=c=s=o=0,i=null,t=!0)),a++;for(t&&yi(e),vi(e),a=1;a<e.length;){if(e[a-1][0]===-1&&e[a][0]===1){let t=e[a-1][1],n=e[a][1],r=di(t,n),i=di(n,t);r>=i?(r>=t.length/2||r>=n.length/2)&&(e.splice(a,0,new ci(0,n.substring(0,r))),e[a-1][1]=t.substring(0,t.length-r),e[a+1][1]=n.substring(r),a++):(i>=t.length/2||i>=n.length/2)&&(e.splice(a,0,new ci(0,t.substring(0,i))),e[a-1][0]=1,e[a-1][1]=n.substring(0,n.length-i),e[a+1][0]=-1,e[a+1][1]=t.substring(i),a++),a++}a++}}var pi=/[^a-z0-9]/i,mi=/\s/,hi=/[\r\n]/,gi=/\n\r?\n$/,_i=/^\r?\n\r?\n/;function vi(e){let t=1;for(;t<e.length-1;){if(e[t-1][0]===0&&e[t+1][0]===0){let n=e[t-1][1],r=e[t][1],i=e[t+1][1],a=ui(n,r);if(a){let e=r.substring(r.length-a);n=n.substring(0,n.length-a),r=e+r.substring(0,r.length-a),i=e+i}let o=n,s=r,c=i,l=bi(n,r)+bi(r,i);for(;r.charAt(0)===i.charAt(0);){n+=r.charAt(0),r=r.substring(1)+i.charAt(0),i=i.substring(1);let e=bi(n,r)+bi(r,i);e>=l&&(l=e,o=n,s=r,c=i)}e[t-1][1]!==o&&(o?e[t-1][1]=o:(e.splice(t-1,1),t--),e[t][1]=s,c?e[t+1][1]=c:(e.splice(t+1,1),t--))}t++}}function yi(e){e.push(new ci(0,``));let t=0,n=0,r=0,i=``,a=``,o;for(;t<e.length;)switch(e[t][0]){case 1:r++,a+=e[t][1],t++;break;case-1:n++,i+=e[t][1],t++;break;case 0:n+r>1?(n!==0&&r!==0&&((o=li(a,i))!==0&&(t-n-r>0&&e[t-n-r-1][0]===0?e[t-n-r-1][1]+=a.substring(0,o):(e.splice(0,0,new ci(0,a.substring(0,o))),t++),a=a.substring(o),i=i.substring(o)),(o=ui(a,i))!==0&&(e[t][1]=a.substring(a.length-o)+e[t][1],a=a.substring(0,a.length-o),i=i.substring(0,i.length-o))),t-=n+r,e.splice(t,n+r),i.length&&(e.splice(t,0,new ci(-1,i)),t++),a.length&&(e.splice(t,0,new ci(1,a)),t++),t++):t!==0&&e[t-1][0]===0?(e[t-1][1]+=e[t][1],e.splice(t,1)):t++,n=r=0,a=i=``}e.at(-1)?.[1]===``&&e.pop();let s=!1;for(t=1;t<e.length-1;)e[t-1][0]===0&&e[t+1][0]===0&&(e[t][1].substring(e[t][1].length-e[t-1][1].length)===e[t-1][1]?(e[t][1]=e[t-1][1]+e[t][1].substring(0,e[t][1].length-e[t-1][1].length),e[t+1][1]=e[t-1][1]+e[t+1][1],e.splice(t-1,1),s=!0):e[t][1].substring(0,e[t+1][1].length)===e[t+1][1]&&(e[t-1][1]+=e[t+1][1],e[t][1]=e[t][1].substring(e[t+1][1].length)+e[t+1][1],e.splice(t+1,1),s=!0)),t++;s&&yi(e)}function bi(e,t){if(!e||!t)return 6;let n=e.charAt(e.length-1),r=t.charAt(0),i=n.match(pi),a=r.match(pi),o=i&&n.match(mi),s=a&&r.match(mi),c=o&&n.match(hi),l=s&&r.match(hi),u=c&&e.match(gi),d=l&&t.match(_i);return u||d?5:c||l?4:i&&!o&&s?3:o||s?2:i||a?1:0}var xi=`Compared values have no visual difference.`,Si="Compared values serialize to the same structure.\nPrinting internal object structure without calling `toJSON` instead.",Ci={},wi,Ti=function(e){return e&&e.__esModule&&Object.prototype.hasOwnProperty.call(e,`default`)?e.default:e}(function(){if(wi)return Ci;wi=1,Object.defineProperty(Ci,"__esModule",{value:!0}),Ci.default=function(e,r,i,a){l(`aLength`,e),l(`bLength`,r),u(`isCommon`,i),u(`foundSubsequence`,a);let o=t(0,e,0,r,i);if(o!==0&&a(o,0,0),e!==o||r!==o){let t=o,s=o,l=n(t,e-1,s,r-1,i),u=e-l,d=r-l,f=o+l;e!==f&&r!==f&&c(0,t,u,s,d,!1,[{foundSubsequence:a,isCommon:i}],[0],[0],{aCommonFollowing:0,aCommonPreceding:0,aEndPreceding:0,aStartFollowing:0,bCommonFollowing:0,bCommonPreceding:0,bEndPreceding:0,bStartFollowing:0,nChangeFollowing:0,nChangePreceding:0,nCommonFollowing:0,nCommonPreceding:0}),l!==0&&a(l,u,d)}};let e=`diff-sequences`,t=(e,t,n,r,i)=>{let a=0;for(;e<t&&n<r&&i(e,n);)e+=1,n+=1,a+=1;return a},n=(e,t,n,r,i)=>{let a=0;for(;e<=t&&n<=r&&i(t,r);)--t,--r,a+=1;return a},r=(e,n,r,i,a,o,s)=>{let c=0,l=-e,u=o[c],d=u;o[c]+=t(u+1,n,i+u-l+1,r,a);let f=e<s?e:s;for(c+=1,l+=2;c<=f;c+=1,l+=2){if(c!==e&&d<o[c])u=o[c];else if(u=d+1,n<=u)return c-1;d=o[c],o[c]=u+t(u+1,n,i+u-l+1,r,a)}return s},i=(e,t,r,i,a,o,s)=>{let c=0,l=e,u=o[c],d=u;o[c]-=n(t,u-1,r,i+u-l-1,a);let f=e<s?e:s;for(c+=1,l-=2;c<=f;c+=1,l-=2){if(c!==e&&o[c]<d)u=o[c];else if((u=d-1)<t)return c-1;d=o[c],o[c]=u-n(t,u-1,r,i+u-l-1,a)}return s},a=(e,r,i,a,o,s,c,l,u,d,f)=>{let p=a-r,m=i-r,h=o-a-m,g=-h-(e-1),_=-h+(e-1),ee=0,v=e<l?e:l;for(let l=0,m=-e;l<=v;l+=1,m+=2){let v=l===0||l!==e&&ee<c[l],te=v?c[l]:ee,y=v?te:te+1,ne=p+y-m,re=t(y+1,i,ne+1,o,s),ie=y+re;if(ee=c[l],c[l]=ie,g<=m&&m<=_){let t=(e-1-(m+h))/2;if(t<=d&&u[t]-1<=ie){let t=p+te-(v?m+1:m-1),c=n(r,te,a,t,s),l=te-c,u=t-c,d=l+1,h=u+1;f.nChangePreceding=e-1,e-1===d+h-r-a?(f.aEndPreceding=r,f.bEndPreceding=a):(f.aEndPreceding=d,f.bEndPreceding=h),f.nCommonPreceding=c,c!==0&&(f.aCommonPreceding=d,f.bCommonPreceding=h),f.nCommonFollowing=re,re!==0&&(f.aCommonFollowing=y+1,f.bCommonFollowing=ne+1);let g=ie+1,_=ne+re+1;return f.nChangeFollowing=e-1,e-1===i+o-g-_?(f.aStartFollowing=i,f.bStartFollowing=o):(f.aStartFollowing=g,f.bStartFollowing=_),!0}}}return!1},o=(e,r,i,a,o,s,c,l,u,d,f)=>{let p=o-i,m=i-r,h=o-a-m,g=h-e,_=h+e,ee=0,v=e<d?e:d;for(let d=0,m=e;d<=v;d+=1,m-=2){let v=d===0||d!==e&&u[d]<ee,te=v?u[d]:ee,y=v?te:te-1,ne=p+y-m,re=n(r,y-1,a,ne-1,s),ie=y-re;if(ee=u[d],u[d]=ie,g<=m&&m<=_){let n=(e+(m-h))/2;if(n<=l&&ie-1<=c[n]){let n=ne-re;if(f.nChangePreceding=e,e===ie+n-r-a?(f.aEndPreceding=r,f.bEndPreceding=a):(f.aEndPreceding=ie,f.bEndPreceding=n),f.nCommonPreceding=re,re!==0&&(f.aCommonPreceding=ie,f.bCommonPreceding=n),f.nChangeFollowing=e-1,e===1)f.nCommonFollowing=0,f.aStartFollowing=i,f.bStartFollowing=o;else{let n=p+te-(v?m-1:m+1),r=t(te,i,n,o,s);f.nCommonFollowing=r,r!==0&&(f.aCommonFollowing=te,f.bCommonFollowing=n);let a=te+r,c=n+r;e-1===i+o-a-c?(f.aStartFollowing=i,f.bStartFollowing=o):(f.aStartFollowing=a,f.bStartFollowing=c)}return!0}}}return!1},s=(t,n,s,c,l,u,d,f,p)=>{let m=c-n,h=l-s,g=s-n,_=l-c,ee=_-g,v=g,te=g;if(d[0]=n-1,f[0]=s,ee%2==0){let e=(t||ee)/2,a=(g+_)/2;for(let t=1;t<=a;t+=1)if(v=r(t,s,l,m,u,d,v),t<e)te=i(t,n,c,h,u,f,te);else if(o(t,n,s,c,l,u,d,v,f,te,p))return}else{let e=((t||ee)+1)/2,o=(g+_+1)/2,y=1;for(v=r(y,s,l,m,u,d,v),y+=1;y<=o;y+=1)if(te=i(y-1,n,c,h,u,f,te),y<e)v=r(y,s,l,m,u,d,v);else if(a(y,n,s,c,l,u,d,v,f,te,p))return}throw Error(`${e}: no overlap aStart=${n} aEnd=${s} bStart=${c} bEnd=${l}`)},c=(e,t,n,r,i,a,o,l,u,d)=>{if(i-r<n-t){if((a=!a)&&o.length===1){let{foundSubsequence:e,isCommon:t}=o[0];o[1]={foundSubsequence:(t,n,r)=>{e(t,r,n)},isCommon:(e,n)=>t(n,e)}}let e=t,s=n;t=r,n=i,r=e,i=s}let{foundSubsequence:f,isCommon:p}=o[+!!a];s(e,t,n,r,i,p,l,u,d);let{nChangePreceding:m,aEndPreceding:h,bEndPreceding:g,nCommonPreceding:_,aCommonPreceding:ee,bCommonPreceding:v,nCommonFollowing:te,aCommonFollowing:y,bCommonFollowing:ne,nChangeFollowing:re,aStartFollowing:ie,bStartFollowing:ae}=d;t<h&&r<g&&c(m,t,h,r,g,a,o,l,u,d),_!==0&&f(_,ee,v),te!==0&&f(te,y,ne),ie<n&&ae<i&&c(re,ie,n,ae,i,a,o,l,u,d)},l=(t,n)=>{if(typeof n!=`number`)throw TypeError(`${e}: ${t} typeof ${typeof n} is not a number`);if(!Number.isSafeInteger(n))throw RangeError(`${e}: ${t} value ${n} is not a safe integer`);if(n<0)throw RangeError(`${e}: ${t} value ${n} is a negative integer`)},u=(t,n)=>{let r=typeof n;if(r!==`function`)throw TypeError(`${e}: ${t} typeof ${r} is not a function`)};return Ci}());function Ei(e,t,n,r,i,a){return e.length===0?r===` `?t&&a.length!==0?n(`${r} ${a}`):``:n(r):n(`${r} ${function(e,t){return e.replace(/\s+$/,e=>t(e))}(e,i)}`)}function ea(e,t,{aColor:n,aIndicator:r,changeLineTrailingSpaceColor:i,emptyFirstOrLastLinePlaceholder:a}){return Ei(e,t,n,r,i,a)}function ta(e,t,{bColor:n,bIndicator:r,changeLineTrailingSpaceColor:i,emptyFirstOrLastLinePlaceholder:a}){return Ei(e,t,n,r,i,a)}function na(e,t,{commonColor:n,commonIndicator:r,commonLineTrailingSpaceColor:i,emptyFirstOrLastLinePlaceholder:a}){return Ei(e,t,n,r,i,a)}function ra(e,t,n,r,{patchColor:i}){return i(`@@ -${e+1},${t-e} +${n+1},${r-n} @@`)}function ia(e,t){let n=e.length,r=t.contextLines,i=r+r,a=n,o=!1,s=0,c=0;for(;c!==n;){let t=c;for(;c!==n&&e[c][0]===0;)c+=1;if(t!==c){if(t===0)c>r&&(a-=c-r,o=!0);else if(c===n){let e=c-t;e>r&&(a-=e-r,o=!0)}else{let e=c-t;e>i&&(a-=e-i,s+=1)}}for(;c!==n&&e[c][0]!==0;)c+=1}let l=s!==0||o;s===0?o&&(a+=1):a+=s+1;let u=a-1,d=[],f=0;l&&d.push(``);let p=0,m=0,h=0,g=0,_=e=>{let n=d.length;d.push(na(e,n===0||n===u,t)),h+=1,g+=1},ee=e=>{let n=d.length;d.push(ea(e,n===0||n===u,t)),h+=1},v=e=>{let n=d.length;d.push(ta(e,n===0||n===u,t)),g+=1};for(c=0;c!==n;){let a=c;for(;c!==n&&e[c][0]===0;)c+=1;if(a!==c){if(a===0){c>r&&(a=c-r,m=p=a,h=p,g=m);for(let t=a;t!==c;t+=1)_(e[t][1])}else if(c===n){let t=c-a>r?a+r:c;for(let n=a;n!==t;n+=1)_(e[n][1])}else{let n=c-a;if(n>i){let o=a+r;for(let t=a;t!==o;t+=1)_(e[t][1]);d[f]=ra(p,h,m,g,t),f=d.length,d.push(``);let s=n-i;p=h+s,m=g+s,h=p,g=m;for(let t=c-r;t!==c;t+=1)_(e[t][1])}else for(let t=a;t!==c;t+=1)_(e[t][1])}}for(;c!==n&&e[c][0]===-1;)ee(e[c][1]),c+=1;for(;c!==n&&e[c][0]===1;)v(e[c][1]),c+=1}return l&&(d[f]=ra(p,h,m,g,t)),d.join(`
`)}function aa(e,t){return e.map((e,n,r)=>{let i=e[1],a=n===0||n===r.length-1;switch(e[0]){case-1:return ea(i,a,t);case 1:return ta(i,a,t);default:return na(i,a,t)}}).join(`
`)}var oa=e=>e,sa=5,ca=0;function la(){return{aAnnotation:`Expected`,aColor:y.green,aIndicator:`-`,bAnnotation:`Received`,bColor:y.red,bIndicator:`+`,changeColor:y.inverse,changeLineTrailingSpaceColor:oa,commonColor:y.dim,commonIndicator:` `,commonLineTrailingSpaceColor:oa,compareKeys:void 0,contextLines:sa,emptyFirstOrLastLinePlaceholder:``,expand:!1,includeChangeCounts:!1,omitAnnotationLines:!1,patchColor:y.yellow,printBasicPrototype:!1,truncateThreshold:ca,truncateAnnotation:`... Diff result is truncated`,truncateAnnotationColor:oa}}function ua(e={}){var t,n;return{...la(),...e,compareKeys:(t=e.compareKeys)&&typeof t==`function`?t:void 0,contextLines:typeof(n=e.contextLines)==`number`&&Number.isSafeInteger(n)&&n>=0?n:sa}}function da(e){return e.length===1&&e[0].length===0}function fa(e){let t=0,n=0;return e.forEach(e=>{switch(e[0]){case-1:t+=1;break;case 1:n+=1}}),{a:t,b:n}}function pa({aAnnotation:e,aColor:t,aIndicator:n,bAnnotation:r,bColor:i,bIndicator:a,includeChangeCounts:o,omitAnnotationLines:s},c){if(s)return``;let l=``,u=``;if(o){let t=String(c.a),i=String(c.b),o=r.length-e.length,s=` `.repeat(Math.max(0,o)),d=` `.repeat(Math.max(0,-o)),f=i.length-t.length,p=` `.repeat(Math.max(0,f)),m=` `.repeat(Math.max(0,-f));l=`${s}  ${n} ${p}${t}`,u=`${d}  ${a} ${m}${i}`}let d=`${n} ${e}${l}`,f=`${a} ${r}${u}`;return`${t(d)}
${i(f)}

`}function ma(e,t,n){return pa(n,fa(e))+(n.expand?aa(e,n):ia(e,n))+(t?n.truncateAnnotationColor(`
${n.truncateAnnotation}`):``)}function ha(e,t,n){let r=ua(n),[i,a]=_a(da(e)?[]:e,da(t)?[]:t,r);return ma(i,a,r)}function ga(e,t,n,r,i){if(da(e)&&da(n)&&(e=[],n=[]),da(t)&&da(r)&&(t=[],r=[]),e.length!==n.length||t.length!==r.length)return ha(e,t,i);let[a,o]=_a(n,r,i),s=0,c=0;return a.forEach(n=>{switch(n[0]){case-1:n[1]=e[s],s+=1;break;case 1:n[1]=t[c],c+=1;break;default:n[1]=t[c],s+=1,c+=1}}),ma(a,o,ua(i))}function _a(e,t,n){let r=n?.truncateThreshold??!1,i=Math.max(Math.floor(n?.truncateThreshold??0),0),a=r?Math.min(e.length,i):e.length,o=r?Math.min(t.length,i):t.length,s=a!==e.length||o!==t.length,c=(n,r)=>e[n]===t[r],l=[],u=0,d=0;for(Ti(a,o,c,(n,r,i)=>{for(;u!==r;u+=1)l.push(new ci(-1,e[u]));for(;d!==i;d+=1)l.push(new ci(1,t[d]));for(;n!==0;--n,u+=1,d+=1)l.push(new ci(0,t[d]))});u!==a;u+=1)l.push(new ci(-1,e[u]));for(;d!==o;d+=1)l.push(new ci(1,t[d]));return[l,s]}function va(e){if(e===void 0)return`undefined`;if(e===null)return`null`;if(Array.isArray(e))return`array`;if(typeof e==`boolean`)return`boolean`;if(typeof e==`function`)return`function`;if(typeof e==`number`)return`number`;if(typeof e==`string`)return`string`;if(typeof e==`bigint`)return`bigint`;if(typeof e==`object`){if(e!=null){if(e.constructor===RegExp)return`regexp`;if(e.constructor===Map)return`map`;if(e.constructor===Set)return`set`;if(e.constructor===Date)return`date`}return`object`}if(typeof e==`symbol`)return`symbol`;throw Error(`value of unknown type: ${e}`)}function ya(e){return e.includes(`\r
`)?`\r
`:`
`}function ba(e,t,n){let r=n?.truncateThreshold??!1,i=Math.max(Math.floor(n?.truncateThreshold??0),0),a=e.length,o=t.length;if(r){let n=e.includes(`
`),r=t.includes(`
`),s=ya(e),c=ya(t),l=n?`${e.split(s,i).join(s)}
`:e,u=r?`${t.split(c,i).join(c)}
`:t;a=l.length,o=u.length}let s=a!==e.length||o!==t.length,c=(n,r)=>e[n]===t[r],l=0,u=0,d=[];return Ti(a,o,c,(n,r,i)=>{l!==r&&d.push(new ci(-1,e.slice(l,r))),u!==i&&d.push(new ci(1,t.slice(u,i))),l=r+n,u=i+n,d.push(new ci(0,t.slice(i,u)))}),l!==a&&d.push(new ci(-1,e.slice(l))),u!==o&&d.push(new ci(1,t.slice(u))),[d,s]}function xa(e,t,n){return t.reduce((t,r)=>t+(r[0]===0?r[1]:r[0]===e&&r[1].length!==0?n(r[1]):``),``)}var Sa=class{op;line;lines;changeColor;constructor(e,t){this.op=e,this.line=[],this.lines=[],this.changeColor=t}pushSubstring(e){this.pushDiff(new ci(this.op,e))}pushLine(){this.lines.push(this.line.length===1?this.line[0][0]===this.op?this.line[0]:new ci(this.op,this.line[0][1]):new ci(this.op,xa(this.op,this.line,this.changeColor))),this.line.length=0}isLineEmpty(){return this.line.length===0}pushDiff(e){this.line.push(e)}align(e){let t=e[1];if(t.includes(`
`)){let e=t.split(`
`),n=e.length-1;e.forEach((e,t)=>{t<n?(this.pushSubstring(e),this.pushLine()):e.length!==0&&this.pushSubstring(e)})}else this.pushDiff(e)}moveLinesTo(e){this.isLineEmpty()||this.pushLine(),e.push(...this.lines),this.lines.length=0}},Ca=class{deleteBuffer;insertBuffer;lines;constructor(e,t){this.deleteBuffer=e,this.insertBuffer=t,this.lines=[]}pushDiffCommonLine(e){this.lines.push(e)}pushDiffChangeLines(e){let t=e[1].length===0;(!t||this.deleteBuffer.isLineEmpty())&&this.deleteBuffer.pushDiff(e),(!t||this.insertBuffer.isLineEmpty())&&this.insertBuffer.pushDiff(e)}flushChangeLines(){this.deleteBuffer.moveLinesTo(this.lines),this.insertBuffer.moveLinesTo(this.lines)}align(e){let t=e[0],n=e[1];if(n.includes(`
`)){let e=n.split(`
`),r=e.length-1;e.forEach((e,n)=>{if(n===0){let n=new ci(t,e);this.deleteBuffer.isLineEmpty()&&this.insertBuffer.isLineEmpty()?(this.flushChangeLines(),this.pushDiffCommonLine(n)):(this.pushDiffChangeLines(n),this.flushChangeLines())}else n<r?this.pushDiffCommonLine(new ci(t,e)):e.length!==0&&this.pushDiffChangeLines(new ci(t,e))})}else this.pushDiffChangeLines(e)}getLines(){return this.flushChangeLines(),this.lines}};function wa(e,t){let n=new Sa(-1,t),r=new Sa(1,t),i=new Ca(n,r);return e.forEach(e=>{switch(e[0]){case-1:n.align(e);break;case 1:r.align(e);break;default:i.align(e)}}),i.getLines()}function Ta(e,t){if(t){let t=e.length-1;return e.some((e,n)=>e[0]===0&&(n!==t||e[1]!==`
`))}return e.some(e=>e[0]===0)}function Ea(e,t,n){if(e!==t&&e.length!==0&&t.length!==0){let r=e.includes(`
`)||t.includes(`
`),[i,a]=eo(r?`${e}
`:e,r?`${t}
`:t,!0,n);if(Ta(i,r)){let e=ua(n);return ma(wa(i,e.changeColor),a,e)}}return ha(e.split(`
`),t.split(`
`),n)}function eo(e,t,n,r){let[i,a]=ba(e,t,r);return n&&fi(i),[i,a]}function to(e,t){let{commonColor:n}=ua(t);return n(e)}var{AsymmetricMatcher:no,DOMCollection:ro,DOMElement:io,Immutable:ao,ReactElement:oo,ReactTestComponent:so}=mr,co=[so,oo,io,ro,ao,no,mr.Error],lo={maxDepth:20,plugins:co},uo={callToJSON:!1,maxDepth:8,plugins:co},fo=(e,t)=>t;function po(e,t,n,r=fo){if(Object.is(e,t))return``;let i=va(e),a=i,o=!1;if(i===`object`&&typeof e.asymmetricMatch==`function`){if(e.$$typeof!==Symbol.for(`jest.asymmetricMatcher`)||typeof e.getExpectedType!=`function`)return;a=e.getExpectedType(),o=a===`string`}if(a!==va(t)){let{aAnnotation:i,aColor:a,aIndicator:o,bAnnotation:s,bColor:c,bIndicator:l}=ua(n),u=vo(uo,n),d=pr(e,u),f=pr(t,u),p=1e5;function m(e){return e.length<=p?e:`${e.slice(0,p)}...`}return d=r(`expected`,m(d)),f=r(`actual`,m(f)),`${a(`${o} ${i}:`)}
${d}

${c(`${l} ${s}:`)}
${f}`}if(!o)switch(i){case`string`:return ha(e.split(`
`),t.split(`
`),n);case`boolean`:case`number`:return mo(e,t,n,r);case`map`:return _o(ho(e),ho(t),n,r);case`set`:return _o(go(e),go(t),n,r);default:return _o(e,t,n,r)}}function mo(e,t,n,r=fo){let i=r(`expected`,pr(e,lo)),a=r(`actual`,pr(t,lo));return i===a?``:ha(i.split(`
`),a.split(`
`),n)}function ho(e){return new Map(Array.from(e.entries()).sort())}function go(e){return new Set(Array.from(e.values()).sort())}function _o(e,t,n,r=fo){let i,a=!1;try{i=yo(e,t,vo(lo,n),n,r)}catch{a=!0}let o=to(xi,n);return i!==void 0&&i!==o||(i=yo(e,t,vo(uo,n),n,r))===o||a||(i=`${to(Si,n)}

${i}`),i}function vo(e,t){let{compareKeys:n,printBasicPrototype:r,maxDepth:i}=ua(t);return{...e,compareKeys:n,printBasicPrototype:r,maxDepth:i??e.maxDepth}}function yo(e,t,n,r,i=fo){let a={...n,indent:0},o=pr(e,a),s=pr(t,a);if(o===s)return to(xi,r);{let a=i(`expected`,pr(e,n)),c=i(`actual`,pr(t,n));return ga(a.split(`
`),c.split(`
`),o.split(`
`),s.split(`
`),r)}}var bo=2e4;function xo(e){return ti(e)===`Object`&&typeof e.asymmetricMatch==`function`}function So(e,t){let n=ti(e);return n===ti(t)&&(n===`Object`||n===`Array`)}function Co(e,t,n,r){let{aAnnotation:i,bAnnotation:a}=ua(n);if(typeof t==`string`&&typeof e==`string`&&t.length>0&&e.length>0&&t.length<=bo&&e.length<=bo&&t!==e){if(t.includes(`
`)||e.includes(`
`))return Ea(t,e,n);let[r]=eo(t,e,!0),o=r.some(e=>e[0]===0),s=ns(i,a);return`${s(i)+function(e){return y.green(is(Sr(e)))}(as(r,-1,o))}
${s(a)+function(e){return y.red(is(Sr(e)))}(as(r,1,o))}`}let o=ii(t,{forceWritable:!0}),{replacedExpected:s,replacedActual:c}=wo(ii(e,{forceWritable:!0}),o);return po(s,c,n,r?function(e){return(t,n)=>(e[t]=n,n)}(r):fo)}function wo(e,t,n=new WeakSet,r=new WeakSet){if(e instanceof Error&&t instanceof Error&&e.cause!==void 0&&t.cause===void 0)return delete e.cause,{replacedActual:e,replacedExpected:t};if(xo(t)){let i=Eo(t,e);return i===void 0?{replacedActual:e,replacedExpected:t}:wo(e,i,n,r)}if(xo(e)){let i=Eo(e,t);return i===void 0?{replacedActual:e,replacedExpected:t}:wo(i,t,n,r)}return e===t||!So(e,t)||n.has(e)||r.has(t)||(n.add(e),r.add(t),ni(t).forEach(i=>{let a=t[i],o=e[i];if(xo(a)){if(a.asymmetricMatch(o)){t[i]=o;return}}else if(xo(o)){if(o.asymmetricMatch(a)){e[i]=a;return}}else if(!So(o,a))return;let s=wo(o,a,n,r);s.replacedActual!==o&&(e[i]=s.replacedActual),s.replacedExpected!==a&&(t[i]=s.replacedExpected)})),{replacedActual:e,replacedExpected:t}}function To(e){if(!xo(e))return!1;let t=e.toString();return t===`ObjectContaining`||t===`ArrayContaining`}function Eo(e,t){if(!To(e)||e.asymmetricMatch(t))return;let n=e.sample;if(e.toString()===`ArrayContaining`)return Array.isArray(n)&&Array.isArray(t)?es(e,n,t):void 0;if(ti(n)===`Object`&&ti(t)===`Object`){let e=Object.create(Object.getPrototypeOf(t),Object.getOwnPropertyDescriptors(t));return Object.defineProperties(e,Object.getOwnPropertyDescriptors(n))}}function es(e,t,n){let r=(t,n)=>Object.create(e,{sample:{value:[n]}}).asymmetricMatch(t),i=[],a=[];for(let e of t)r(n,e)?i.push(e):a.push(e);let o=n.map((e,t)=>t).filter(e=>!r(i,n[e])),s=[...n];for(let e of a){let t=o.findIndex(t=>ts(e,n[t]));t===-1?s.push(e):s[o.splice(t,1)[0]]=e}return s}function ts(e,t){return xo(e)?To(e)&&So(t,e.sample):So(t,e)}function ns(...e){let t=e.reduce((e,t)=>t.length>e?t.length:e,0);return e=>`${e}: ${` `.repeat(t-e.length)}`}var rs=`·`;function is(e){return e.replace(/\s+$/gm,e=>rs.repeat(e.length))}function as(e,t,n){return e.reduce((e,r)=>e+(r[0]===0?r[1]:r[0]===t?n?y.inverse(r[1]):r[1]:``),``)}var{bind:os,call:ss}=Function.prototype,cs=os.bind(ss),ls=globalThis.WeakRef;cs(Array.prototype.at),cs(Array.prototype.push),cs(Array.prototype.shift),cs(Set.prototype.add),cs(Set.prototype.clear);var us=cs(Set.prototype.delete);cs(Set.prototype.has),cs(WeakMap.prototype.get),cs(WeakMap.prototype.set),cs(ls.prototype.deref),cs(FinalizationRegistry.prototype.register),cs(String.prototype.includes);function ds(e){return typeof e==`function`&&`_isMockFunction`in e&&e._isMockFunction===!0}var fs=new Set,ps=new Set;new FinalizationRegistry(e=>{us(fs,e),us(ps,e)});var ms=`@@__IMMUTABLE_RECORD__@@`,hs=`@@__IMMUTABLE_ITERABLE__@@`,gs=Object.getPrototypeOf({});function _s(e){return e instanceof Error?`<unserializable>: ${e.message}`:typeof e==`string`?`<unserializable>: ${e}`:`<unserializable>`}function vs(e,t=new WeakMap){if(!e||typeof e==`string`)return e;if(e instanceof Error&&`toJSON`in e&&typeof e.toJSON==`function`){let n=e.toJSON();return n&&n!==e&&typeof n==`object`&&(typeof e.message==`string`&&ys(()=>n.message??=bs(e.message)),typeof e.stack==`string`&&ys(()=>n.stack??=e.stack),typeof e.name==`string`&&ys(()=>n.name??=e.name),e.cause!=null&&ys(()=>n.cause??=vs(e.cause,t))),vs(n,t)}if(typeof e==`function`)return`Function<${e.name||`anonymous`}>`;if(typeof e==`symbol`)return e.toString();if(typeof e!=`object`)return e;if(typeof Buffer<`u`&&e instanceof Buffer)return`<Buffer(${e.length}) ...>`;if(typeof Uint8Array<`u`&&e instanceof Uint8Array)return`<Uint8Array(${e.length}) ...>`;if(e&&(e[hs]||e[ms]))return vs(e.toJSON(),t);if(e instanceof Promise||e.constructor&&e.constructor.prototype===`AsyncFunction`)return`Promise`;if(typeof Element<`u`&&e instanceof Element)return e.tagName;if(typeof e.toJSON==`function`)return vs(e.toJSON(),t);if(t.has(e))return t.get(e);if(Array.isArray(e)){let n=Array(e.length);return t.set(e,n),e.forEach((e,r)=>{try{n[r]=vs(e,t)}catch(e){n[r]=_s(e)}}),n}{let n=Object.create(null);t.set(e,n);let r=e;for(;r&&r!==gs;)Object.getOwnPropertyNames(r).forEach(r=>{if(!(r in n))try{n[r]=vs(e[r],t)}catch(e){delete n[r],n[r]=_s(e)}}),r=Object.getPrototypeOf(r);return e instanceof Error&&ys(()=>n.message=bs(e.message)),n}}function ys(e){try{return e()}catch{}}function bs(e){return e.replace(/\(0\s?,\s?__vite_ssr_import_\d+__.(\w+)\)/g,`$1`).replace(/__(vite_ssr_import|vi_import)_\d+__\./g,``).replace(/getByTestId('__vitest_\d+__')/g,`page`)}function xs(e,t,n=new WeakSet){if(!e||typeof e!=`object`)return{message:String(e)};let r=e;if(r.showDiff||r.showDiff===void 0&&r.expected!==void 0&&r.actual!==void 0){let e={...t,...r.diffOptions};r.diff=Co(r.actual,r.expected,e,r),r.expected=Ss(r.expected,e),r.actual=Ss(r.actual,e)}try{!n.has(r)&&typeof r.cause==`object`&&(n.add(r),r.cause=xs(r.cause,t,n))}catch{}try{return vs(r)}catch(e){return vs(Error(`Failed to fully serialize error: ${e?.message}
Inner error message: ${r?.message}`))}}function Ss(e,t){return typeof e==`string`?e:pr(e,function(e){return vo(lo,e)}(t))}var Cs=Object.defineProperty,ws=(e,t,n)=>t in e?Cs(e,t,{enumerable:!0,configurable:!0,writable:!0,value:n}):e[t]=n,S=(e,t)=>Cs(e,`name`,{value:t,configurable:!0}),Ts=(e,t)=>{for(var n in t)Cs(e,n,{get:t[n],enumerable:!0})},Es=(e,t,n)=>ws(e,typeof t==`symbol`?t:t+``,n),ec={};Ts(ec,{addChainableMethod:()=>df,addLengthGuard:()=>Sd,addMethod:()=>ef,addProperty:()=>bd,checkError:()=>tc,compareByInspect:()=>pf,eql:()=>bu,events:()=>gd,expectTypes:()=>pc,flag:()=>C,getActual:()=>mc,getMessage:()=>pu,getName:()=>yf,getOperator:()=>vf,getOwnEnumerableProperties:()=>hf,getOwnEnumerablePropertySymbols:()=>mf,getPathInfo:()=>md,hasProperty:()=>dd,inspect:()=>T,isNaN:()=>gf,isNumeric:()=>xf,isProxyEnabled:()=>yd,isRegExp:()=>bf,objDisplay:()=>fu,overwriteChainableMethod:()=>ff,overwriteMethod:()=>nf,overwriteProperty:()=>tf,proxify:()=>Td,test:()=>lc,transferFlags:()=>mu,type:()=>uc});var tc={};Ts(tc,{compatibleConstructor:()=>ac,compatibleInstance:()=>ic,compatibleMessage:()=>oc,getConstructorName:()=>sc,getMessage:()=>cc});function nc(e){return e instanceof Error||Object.prototype.toString.call(e)===`[object Error]`}S(nc,`isErrorInstance`);function rc(e){return Object.prototype.toString.call(e)===`[object RegExp]`}S(rc,`isRegExp`);function ic(e,t){return nc(t)&&e===t}S(ic,`compatibleInstance`);function ac(e,t){return nc(t)?e.constructor===t.constructor||e instanceof t.constructor:(typeof t==`object`||typeof t==`function`)&&t.prototype?e.constructor===t||e instanceof t:!1}S(ac,`compatibleConstructor`);function oc(e,t){let n=typeof e==`string`?e:e.message;return n===void 0?!1:rc(t)?t.test(n):typeof t==`string`&&n.indexOf(t)!==-1}S(oc,`compatibleMessage`);function sc(e){let t=e;return nc(e)?t=e.constructor.name:typeof e==`function`&&(t=e.name)===``&&(t=new e().name||t),t}S(sc,`getConstructorName`);function cc(e){let t=``;return e&&e.message?t=e.message:typeof e==`string`&&(t=e),t}S(cc,`getMessage`);function C(e,t,n){let r=e.__flags||=Object.create(null);if(arguments.length===3)r[t]=n;else return r[t]}S(C,`flag`);function lc(e,t){let n=C(e,`negate`),r=t[0];return n?!r:r}S(lc,`test`);function uc(e){if(e===void 0)return`undefined`;if(e===null)return`null`;let t=e[Symbol.toStringTag];return typeof t==`string`?t:Object.prototype.toString.call(e).slice(8,-1)}S(uc,`type`);var dc=`captureStackTrace`in Error,fc=class e extends Error{constructor(t=`Unspecified AssertionError`,n,r){super(t),Es(this,`message`),this.message=t,dc&&Error.captureStackTrace(this,r||e);for(let e in n)e in this||(this[e]=n[e])}get name(){return`AssertionError`}get ok(){return!1}toJSON(e){return{...this,name:this.name,message:this.message,ok:!1,stack:e===!1?void 0:this.stack}}};S(fc,`AssertionError`);var w=fc;function pc(e,t){let n=C(e,`message`),r=C(e,`ssfi`);n=n?n+`: `:``,e=C(e,`object`),(t=t.map(function(e){return e.toLowerCase()})).sort();let i=t.map(function(e,n){let r=~[`a`,`e`,`i`,`o`,`u`].indexOf(e.charAt(0))?`an`:`a`;return(t.length>1&&n===t.length-1?`or `:``)+r+` `+e}).join(`, `),a=uc(e).toLowerCase();if(!t.some(function(e){return a===e}))throw new w(n+`object tested must be `+i+`, but `+a+` given`,void 0,r)}S(pc,`expectTypes`);function mc(e,t){return t.length>4?t[4]:e._obj}S(mc,`getActual`);var hc={bold:[`1`,`22`],dim:[`2`,`22`],italic:[`3`,`23`],underline:[`4`,`24`],inverse:[`7`,`27`],hidden:[`8`,`28`],strike:[`9`,`29`],black:[`30`,`39`],red:[`31`,`39`],green:[`32`,`39`],yellow:[`33`,`39`],blue:[`34`,`39`],magenta:[`35`,`39`],cyan:[`36`,`39`],white:[`37`,`39`],brightblack:[`30;1`,`39`],brightred:[`31;1`,`39`],brightgreen:[`32;1`,`39`],brightyellow:[`33;1`,`39`],brightblue:[`34;1`,`39`],brightmagenta:[`35;1`,`39`],brightcyan:[`36;1`,`39`],brightwhite:[`37;1`,`39`],grey:[`90`,`39`]},gc={special:`cyan`,number:`yellow`,bigint:`yellow`,boolean:`yellow`,undefined:`grey`,null:`bold`,string:`green`,symbol:`green`,date:`magenta`,regexp:`red`},_c=`…`;function vc(e,t){let n=hc[gc[t]]||hc[t]||``;return n?`[${n[0]}m${String(e)}[${n[1]}m`:String(e)}S(vc,`colorise`);function yc({showHidden:e=!1,depth:t=2,colors:n=!1,customInspect:r=!0,showProxy:i=!1,maxArrayLength:a=1/0,breakLength:o=1/0,seen:s=[],truncate:c=1/0,stylize:l=String}={},u){let d={showHidden:!!e,depth:Number(t),colors:!!n,customInspect:!!r,showProxy:!!i,maxArrayLength:Number(a),breakLength:Number(o),truncate:Number(c),seen:s,inspect:u,stylize:l};return d.colors&&(d.stylize=vc),d}S(yc,`normaliseOptions`);function bc(e){return e>=`\ud800`&&e<=`\udbff`}S(bc,`isHighSurrogate`);function xc(e,t,n=_c){e=String(e);let r=n.length,i=e.length;if(r>t&&i>r)return n;if(i>t&&i>r){let i=t-r;return i>0&&bc(e[i-1])&&--i,`${e.slice(0,i)}${n}`}return e}S(xc,`truncate`);function Sc(e,t,n,r=`, `){n||=t.inspect;let i=e.length;if(i===0)return``;let a=t.truncate,o=``,s=``,c=``;for(let l=0;l<i;l+=1){let i=l+1===e.length,u=l+2===e.length;c=`${_c}(${e.length-l})`;let d=e[l];t.truncate=a-o.length-(i?0:r.length);let f=s||n(d,t)+(i?``:r),p=o.length+f.length,m=p+c.length;if(i&&p>a&&o.length+c.length<=a||!i&&!u&&m>a||(s=i?``:n(e[l+1],t)+(u?``:r),!i&&u&&m>a&&p+s.length>a))break;if(o+=f,!i&&!u&&p+s.length>=a){c=`${_c}(${e.length-l-1})`;break}c=``}return`${o}${c}`}S(Sc,`inspectList`);function Cc(e){return e.match(/^[a-zA-Z_][a-zA-Z_0-9]*$/)?e:JSON.stringify(e).replace(/'/g,`\\'`).replace(/\\"/g,`"`).replace(/(^"|"$)/g,`'`)}S(Cc,`quoteComplexKey`);function wc([e,t],n){return n.truncate-=2,typeof e==`string`?e=Cc(e):typeof e!=`number`&&(e=`[${n.inspect(e,n)}]`),n.truncate-=e.length,t=n.inspect(t,n),`${e}: ${t}`}S(wc,`inspectProperty`);function Tc(e,t){let n=Object.keys(e).slice(e.length);if(!e.length&&!n.length)return`[]`;t.truncate-=4;let r=Sc(e,t);t.truncate-=r.length;let i=``;return n.length&&(i=Sc(n.map(t=>[t,e[t]]),t,wc)),`[ ${r}${i?`, ${i}`:``} ]`}S(Tc,`inspectArray`);var Ec=S(e=>typeof Buffer==`function`&&e instanceof Buffer?`Buffer`:e[Symbol.toStringTag]?e[Symbol.toStringTag]:e.constructor.name,`getArrayName`);function el(e,t){let n=Ec(e);t.truncate-=n.length+4;let r=Object.keys(e).slice(e.length);if(!e.length&&!r.length)return`${n}[]`;let i=``;for(let n=0;n<e.length;n++){let r=`${t.stylize(xc(e[n],t.truncate),`number`)}${n===e.length-1?``:`, `}`;if(t.truncate-=r.length,e[n]!==e.length&&t.truncate<=3){i+=`${_c}(${e.length-e[n]+1})`;break}i+=r}let a=``;return r.length&&(a=Sc(r.map(t=>[t,e[t]]),t,wc)),`${n}[ ${i}${a?`, ${a}`:``} ]`}S(el,`inspectTypedArray`);function tl(e,t){let n=e.toJSON();if(n===null)return`Invalid Date`;let r=n.split(`T`),i=r[0];return t.stylize(`${i}T${xc(r[1],t.truncate-i.length-1)}`,`date`)}S(tl,`inspectDate`);function nl(e,t){let n=e[Symbol.toStringTag]||`Function`,r=e.name;return r?t.stylize(`[${n} ${xc(r,t.truncate-11)}]`,`special`):t.stylize(`[${n}]`,`special`)}S(nl,`inspectFunction`);function rl([e,t],n){return n.truncate-=4,e=n.inspect(e,n),n.truncate-=e.length,t=n.inspect(t,n),`${e} => ${t}`}S(rl,`inspectMapEntry`);function il(e){let t=[];return e.forEach((e,n)=>{t.push([n,e])}),t}S(il,`mapToEntries`);function al(e,t){return e.size===0?`Map{}`:(t.truncate-=7,`Map{ ${Sc(il(e),t,rl)} }`)}S(al,`inspectMap`);var ol=Number.isNaN||(e=>e!==e);function sl(e,t){return ol(e)?t.stylize(`NaN`,`number`):e===1/0?t.stylize(`Infinity`,`number`):e===-1/0?t.stylize(`-Infinity`,`number`):e===0?t.stylize(1/e==1/0?`+0`:`-0`,`number`):t.stylize(xc(String(e),t.truncate),`number`)}S(sl,`inspectNumber`);function cl(e,t){let n=xc(e.toString(),t.truncate-1);return n!==_c&&(n+=`n`),t.stylize(n,`bigint`)}S(cl,`inspectBigInt`);function ll(e,t){let n=e.toString().split(`/`)[2],r=t.truncate-(2+n.length),i=e.source;return t.stylize(`/${xc(i,r)}/${n}`,`regexp`)}S(ll,`inspectRegExp`);function ul(e){let t=[];return e.forEach(e=>{t.push(e)}),t}S(ul,`arrayFromSet`);function dl(e,t){return e.size===0?`Set{}`:(t.truncate-=7,`Set{ ${Sc(ul(e),t)} }`)}S(dl,`inspectSet`);var fl=RegExp(`['\\u0000-\\u001f\\u007f-\\u009f\\u00ad\\u0600-\\u0604\\u070f\\u17b4\\u17b5\\u200c-\\u200f\\u2028-\\u202f\\u2060-\\u206f\\ufeff\\ufff0-\\uffff]`,`g`),pl={"\b":`\\b`,"	":`\\t`,"\n":`\\n`,"\f":`\\f`,"\r":`\\r`,"'":`\\'`,"\\":`\\\\`},ml=16,hl=4;function gl(e){return pl[e]||`\\u${`0000${e.charCodeAt(0).toString(ml)}`.slice(-hl)}`}S(gl,`escape`);function _l(e,t){return fl.test(e)&&(e=e.replace(fl,gl)),t.stylize(`'${xc(e,t.truncate-2)}'`,`string`)}S(_l,`inspectString`);function vl(e){return`description`in Symbol.prototype?e.description?`Symbol(${e.description})`:`Symbol()`:e.toString()}S(vl,`inspectSymbol`);var yl=S(()=>`Promise{…}`,`getPromiseValue`);function bl(e,t){let n=Object.getOwnPropertyNames(e),r=Object.getOwnPropertySymbols?Object.getOwnPropertySymbols(e):[];if(n.length===0&&r.length===0)return`{}`;if(t.truncate-=4,t.seen=t.seen||[],t.seen.includes(e))return`[Circular]`;t.seen.push(e);let i=Sc(n.map(t=>[t,e[t]]),t,wc),a=Sc(r.map(t=>[t,e[t]]),t,wc);t.seen.pop();let o=``;return i&&a&&(o=`, `),`{ ${i}${o}${a} }`}S(bl,`inspectObject`);var xl=typeof Symbol<`u`&&Symbol.toStringTag?Symbol.toStringTag:!1;function Sl(e,t){let n=``;return xl&&xl in e&&(n=e[xl]),(n||=e.constructor.name)&&n!==`_class`||(n=`<Anonymous Class>`),t.truncate-=n.length,`${n}${bl(e,t)}`}S(Sl,`inspectClass`);function Cl(e,t){return e.length===0?`Arguments[]`:(t.truncate-=13,`Arguments[ ${Sc(e,t)} ]`)}S(Cl,`inspectArguments`);var wl=[`stack`,`line`,`column`,`name`,`message`,`fileName`,`lineNumber`,`columnNumber`,`number`,`description`,`cause`];function Tl(e,t){let n=Object.getOwnPropertyNames(e).filter(e=>wl.indexOf(e)===-1),r=e.name;t.truncate-=r.length;let i=``;if(typeof e.message==`string`?i=xc(e.message,t.truncate):n.unshift(`message`),i=i?`: ${i}`:``,t.truncate-=i.length+5,t.seen=t.seen||[],t.seen.includes(e))return`[Circular]`;t.seen.push(e);let a=Sc(n.map(t=>[t,e[t]]),t,wc);return`${r}${i}${a?` { ${a} }`:``}`}S(Tl,`inspectObject`);function El([e,t],n){return n.truncate-=3,t?`${n.stylize(String(e),`yellow`)}=${n.stylize(`"${t}"`,`string`)}`:`${n.stylize(String(e),`yellow`)}`}S(El,`inspectAttribute`);function eu(e,t){return Sc(e,t,tu,`
`)}S(eu,`inspectNodeCollection`);function tu(e,t){switch(e.nodeType){case 1:return nu(e,t);case 3:return t.inspect(e.data,t);default:return t.inspect(e,t)}}S(tu,`inspectNode`);function nu(e,t){let n=e.getAttributeNames(),r=e.tagName.toLowerCase(),i=t.stylize(`<${r}`,`special`),a=t.stylize(`>`,`special`),o=t.stylize(`</${r}>`,`special`);t.truncate-=r.length*2+5;let s=``;n.length>0&&(s+=` `,s+=Sc(n.map(t=>[t,e.getAttribute(t)]),t,El,` `)),t.truncate-=s.length;let c=t.truncate,l=eu(e.children,t);return l&&l.length>c&&(l=`${_c}(${e.children.length})`),`${i}${s}${a}${l}${o}`}S(nu,`inspectHTML`);var ru=typeof Symbol==`function`&&typeof Symbol.for==`function`?Symbol.for(`chai/inspect`):`@@chai/inspect`,iu=Symbol.for(`nodejs.util.inspect.custom`),au=new WeakMap,ou={},su={undefined:S((e,t)=>t.stylize(`undefined`,`undefined`),`undefined`),null:S((e,t)=>t.stylize(`null`,`null`),`null`),boolean:S((e,t)=>t.stylize(String(e),`boolean`),`boolean`),Boolean:S((e,t)=>t.stylize(String(e),`boolean`),`Boolean`),number:sl,Number:sl,bigint:cl,BigInt:cl,string:_l,String:_l,function:nl,Function:nl,symbol:vl,Symbol:vl,Array:Tc,Date:tl,Map:al,Set:dl,RegExp:ll,Promise:yl,WeakSet:S((e,t)=>t.stylize(`WeakSet{…}`,`special`),`WeakSet`),WeakMap:S((e,t)=>t.stylize(`WeakMap{…}`,`special`),`WeakMap`),Arguments:Cl,Int8Array:el,Uint8Array:el,Uint8ClampedArray:el,Int16Array:el,Uint16Array:el,Int32Array:el,Uint32Array:el,Float32Array:el,Float64Array:el,Generator:S(()=>``,`Generator`),DataView:S(()=>``,`DataView`),ArrayBuffer:S(()=>``,`ArrayBuffer`),Error:Tl,HTMLCollection:eu,NodeList:eu},cu=S((e,t,n,r)=>ru in e&&typeof e[ru]==`function`?e[ru](t):iu in e&&typeof e[iu]==`function`?e[iu](t.depth,t,r):`inspect`in e&&typeof e.inspect==`function`?e.inspect(t.depth,t):`constructor`in e&&au.has(e.constructor)?au.get(e.constructor)(e,t):ou[n]?ou[n](e,t):``,`inspectCustom`),lu=Object.prototype.toString;function uu(e,t={}){let n=yc(t,uu),{customInspect:r}=n,i=e===null?`null`:typeof e;if(i===`object`&&(i=lu.call(e).slice(8,-1)),i in su)return su[i](e,n);if(r&&e){let t=cu(e,n,i,uu);if(t)return typeof t==`string`?t:uu(t,n)}let a=e?Object.getPrototypeOf(e):!1;return a===Object.prototype||a===null?bl(e,n):e&&typeof HTMLElement==`function`&&e instanceof HTMLElement?nu(e,n):`constructor`in e?e.constructor===Object?bl(e,n):Sl(e,n):e===Object(e)?bl(e,n):n.stylize(String(e),i)}S(uu,`inspect`);var du={includeStack:!1,showDiff:!0,truncateThreshold:40,useProxy:!0,proxyExcludedKeys:[`then`,`catch`,`inspect`,`toJSON`],deepEqual:null};function T(e,t,n,r){return uu(e,{colors:r,depth:n===void 0?2:n,showHidden:t,truncate:du.truncateThreshold?du.truncateThreshold:1/0})}S(T,`inspect`);function fu(e){let t=T(e),n=Object.prototype.toString.call(e);if(du.truncateThreshold&&t.length>=du.truncateThreshold){if(n===`[object Function]`){let t=e;return!t.name||t.name===``?`[Function]`:`[Function: `+t.name+`]`}if(n===`[object Array]`)return`[ Array(`+e.length+`) ]`;if(n===`[object Object]`){let t=Object.keys(e);return`{ Object (`+(t.length>2?t.splice(0,2).join(`, `)+`, ...`:t.join(`, `))+`) }`}return t}return t}S(fu,`objDisplay`);function pu(e,t){let n=C(e,`negate`),r=C(e,`object`),i=t[3],a=mc(e,t),o=n?t[2]:t[1],s=C(e,`message`);typeof o==`function`&&(o=o());let c=(o||``).replace(/#\{(this|act|exp)\}/g,function(e,t){return fu(t===`this`?r:t===`act`?a:i)});return s?s+`: `+c:c}S(pu,`getMessage`);function mu(e,t,n){let r=e,i=t,a=r.__flags||=Object.create(null),o=i.__flags||=Object.create(null);n=arguments.length!==3||n;for(let e in a)(n||e!==`object`&&e!==`ssfi`&&e!==`lockSsfi`&&e!=`message`)&&(o[e]=a[e])}S(mu,`transferFlags`);function hu(e){if(e===void 0)return`undefined`;if(e===null)return`null`;let t=e[Symbol.toStringTag];return typeof t==`string`?t:Object.prototype.toString.call(e).slice(8,-1)}S(hu,`type`);function gu(){this._key=`chai/deep-eql__`+Math.random()+Date.now()}S(gu,`FakeMap`),gu.prototype={get:S(function(e){return e[this._key]},`get`),set:S(function(e,t){Object.isExtensible(e)&&Object.defineProperty(e,this._key,{value:t,configurable:!0})},`set`)};var _u=typeof WeakMap==`function`?WeakMap:gu;function vu(e,t,n){if(!n||ld(e)||ld(t))return null;var r=n.get(e);if(r){var i=r.get(t);if(typeof i==`boolean`)return i}return null}S(vu,`memoizeCompare`);function yu(e,t,n,r){if(!(!n||ld(e)||ld(t))){var i=n.get(e);i?i.set(t,r):((i=new _u).set(t,r),n.set(e,i))}}S(yu,`memoizeSet`);var bu=xu;function xu(e,t,n){if(n&&n.comparator)return Cu(e,t,n);var r=Su(e,t);return r===null?Cu(e,t,n):r}S(xu,`deepEqual`);function Su(e,t){return e===t?e!==0||1/e==1/t:e!==e&&t!==t?!0:ld(e)||ld(t)?!1:null}S(Su,`simpleEqual`);function Cu(e,t,n){n||={},n.memoize=n.memoize===!1?!1:n.memoize||new _u;var r=n&&n.comparator,i=vu(e,t,n.memoize);if(i!==null)return i;var a=vu(t,e,n.memoize);if(a!==null)return a;if(r){var o=r(e,t);if(o===!1||o===!0)return yu(e,t,n.memoize,o),o;var s=Su(e,t);if(s!==null)return s}var c=hu(e);if(c!==hu(t))return yu(e,t,n.memoize,!1),!1;yu(e,t,n.memoize,!0);var l=wu(e,t,c,n);return yu(e,t,n.memoize,l),l}S(Cu,`extensiveDeepEqual`);function wu(e,t,n,r){switch(n){case`String`:case`Number`:case`Boolean`:case`Date`:return xu(e.valueOf(),t.valueOf());case`Promise`:case`Symbol`:case`function`:case`WeakMap`:case`WeakSet`:return e===t;case`Error`:return sd(e,t,[`name`,`message`,`code`],r);case`Arguments`:case`Int8Array`:case`Uint8Array`:case`Uint8ClampedArray`:case`Int16Array`:case`Uint16Array`:case`Int32Array`:case`Uint32Array`:case`Float32Array`:case`Float64Array`:case`Array`:return ed(e,t,r);case`RegExp`:return Tu(e,t);case`Generator`:return td(e,t,r);case`DataView`:return ed(new Uint8Array(e.buffer),new Uint8Array(t.buffer),r);case`ArrayBuffer`:return ed(new Uint8Array(e),new Uint8Array(t),r);case`Set`:case`Map`:return Eu(e,t,r);case`Temporal.PlainDate`:case`Temporal.PlainTime`:case`Temporal.PlainDateTime`:case`Temporal.Instant`:case`Temporal.ZonedDateTime`:case`Temporal.PlainYearMonth`:case`Temporal.PlainMonthDay`:return e.equals(t);case`Temporal.Duration`:return e.total(`nanoseconds`)===t.total(`nanoseconds`);case`Temporal.TimeZone`:case`Temporal.Calendar`:return e.toString()===t.toString();default:return cd(e,t,r)}}S(wu,`extensiveDeepEqualByType`);function Tu(e,t){return e.toString()===t.toString()}S(Tu,`regexpEqual`);function Eu(e,t,n){try{if(e.size!==t.size)return!1;if(e.size===0)return!0}catch{return!1}var r=[],i=[];return e.forEach(S(function(e,t){r.push([e,t])},`gatherEntries`)),t.forEach(S(function(e,t){i.push([e,t])},`gatherEntries`)),ed(r.sort(),i.sort(),n)}S(Eu,`entriesEqual`);function ed(e,t,n){var r=e.length;if(r!==t.length)return!1;if(r===0)return!0;for(var i=-1;++i<r;)if(xu(e[i],t[i],n)===!1)return!1;return!0}S(ed,`iterableEqual`);function td(e,t,n){return ed(id(e),id(t),n)}S(td,`generatorEqual`);function nd(e){return typeof Symbol<`u`&&typeof e==`object`&&Symbol.iterator!==void 0&&typeof e[Symbol.iterator]==`function`}S(nd,`hasIteratorFunction`);function rd(e){if(nd(e))try{return id(e[Symbol.iterator]())}catch{return[]}return[]}S(rd,`getIteratorEntries`);function id(e){for(var t=e.next(),n=[t.value];t.done===!1;)t=e.next(),n.push(t.value);return n}S(id,`getGeneratorEntries`);function ad(e){var t=[];for(var n in e)t.push(n);return t}S(ad,`getEnumerableKeys`);function od(e){for(var t=[],n=Object.getOwnPropertySymbols(e),r=0;r<n.length;r+=1){var i=n[r];Object.getOwnPropertyDescriptor(e,i).enumerable&&t.push(i)}return t}S(od,`getEnumerableSymbols`);function sd(e,t,n,r){var i=n.length;if(i===0)return!0;for(var a=0;a<i;a+=1)if(xu(e[n[a]],t[n[a]],r)===!1)return!1;return!0}S(sd,`keysEqual`);function cd(e,t,n){var r=ad(e),i=ad(t),a=od(e),o=od(t);if(r=r.concat(a),i=i.concat(o),r.length&&r.length===i.length)return ed(ud(r).sort(),ud(i).sort())!==!1&&sd(e,t,r,n);var s=rd(e),c=rd(t);return s.length&&s.length===c.length?(s.sort(),c.sort(),ed(s,c,n)):r.length===0&&s.length===0&&i.length===0&&c.length===0}S(cd,`objectEqual`);function ld(e){return typeof e!=`object`||!e}S(ld,`isPrimitive`);function ud(e){return e.map(S(function(e){return typeof e==`symbol`?e.toString():e},`mapSymbol`))}S(ud,`mapSymbols`);function dd(e,t){return e!=null&&t in Object(e)}S(dd,`hasProperty`);function fd(e){return e.replace(/([^\\])\[/g,`$1.[`).match(/(\\\.|[^.]+?)+/g).map(e=>{if(e===`constructor`||e===`__proto__`||e===`prototype`)return{};let t=/^\[(\d+)\]$/.exec(e);return t?{i:parseFloat(t[1])}:{p:e.replace(/\\([.[\]])/g,`$1`)}})}S(fd,`parsePath`);function pd(e,t,n){let r=e,i=null;n=n===void 0?t.length:n;for(let e=0;e<n;e++){let a=t[e];r&&(r=a.p===void 0?r[a.i]:r[a.p],e===n-1&&(i=r))}return i}S(pd,`internalGetPathValue`);function md(e,t){let n=fd(t),r=n[n.length-1],i={parent:n.length>1?pd(e,n,n.length-1):e,name:r.p||r.i,value:pd(e,n)};return i.exists=dd(i.parent,i.name),i}S(md,`getPathInfo`);var hd=class e{constructor(t,n,r,i){return Es(this,`__flags`,{}),C(this,`ssfi`,r||e),C(this,`lockSsfi`,i),C(this,`object`,t),C(this,`message`,n),C(this,`eql`,du.deepEqual||bu),Td(this)}static get includeStack(){return console.warn(`Assertion.includeStack is deprecated, use chai.config.includeStack instead.`),du.includeStack}static set includeStack(e){console.warn(`Assertion.includeStack is deprecated, use chai.config.includeStack instead.`),du.includeStack=e}static get showDiff(){return console.warn(`Assertion.showDiff is deprecated, use chai.config.showDiff instead.`),du.showDiff}static set showDiff(e){console.warn(`Assertion.showDiff is deprecated, use chai.config.showDiff instead.`),du.showDiff=e}static addProperty(e,t){bd(this.prototype,e,t)}static addMethod(e,t){ef(this.prototype,e,t)}static addChainableMethod(e,t,n){df(this.prototype,e,t,n)}static overwriteProperty(e,t){tf(this.prototype,e,t)}static overwriteMethod(e,t){nf(this.prototype,e,t)}static overwriteChainableMethod(e,t,n){ff(this.prototype,e,t,n)}assert(e,t,n,r,i,a){let o=lc(this,arguments);if(!1!==a&&(a=!0),r===void 0&&i===void 0&&(a=!1),!0!==du.showDiff&&(a=!1),!o){t=pu(this,arguments);let e={actual:mc(this,arguments),expected:r,showDiff:a},n=vf(this,arguments);throw n&&(e.operator=n),new w(t,e,du.includeStack?this.assert:C(this,`ssfi`))}}get _obj(){return C(this,`object`)}set _obj(e){C(this,`object`,e)}};S(hd,`Assertion`);var E=hd,gd=new EventTarget,_d=class extends Event{constructor(e,t,n){super(e),this.name=String(t),this.fn=n}};S(_d,`PluginEvent`);var vd=_d;function yd(){return du.useProxy&&typeof Proxy<`u`&&typeof Reflect<`u`}S(yd,`isProxyEnabled`);function bd(e,t,n){n=n===void 0?function(){}:n,Object.defineProperty(e,t,{get:S(function e(){!yd()&&!C(this,`lockSsfi`)&&C(this,`ssfi`,e);let t=n.call(this);if(t!==void 0)return t;let r=new E;return mu(this,r),r},`propertyGetter`),configurable:!0}),gd.dispatchEvent(new vd(`addProperty`,t,n))}S(bd,`addProperty`);var xd=Object.getOwnPropertyDescriptor(function(){},`length`);function Sd(e,t,n){return xd?.configurable&&Object.defineProperty(e,"length",{get:S(function(){throw Error(n?`Invalid Chai property: `+t+`.length. Due to a compatibility issue, "length" cannot directly follow "`+t+`". Use "`+t+`.lengthOf" instead.`:`Invalid Chai property: `+t+`.length. See docs for proper usage of "`+t+`".`)},`get`)}),e}S(Sd,`addLengthGuard`);function Cd(e){let t=Object.getOwnPropertyNames(e);function n(e){t.indexOf(e)===-1&&t.push(e)}S(n,`addProperty`);let r=Object.getPrototypeOf(e);for(;r!==null;)Object.getOwnPropertyNames(r).forEach(n),r=Object.getPrototypeOf(r);return t}S(Cd,`getProperties`);var wd=[`__flags`,`__methods`,`_obj`,`assert`];function Td(e,t){return yd()?new Proxy(e,{get:S(function e(n,r){if(typeof r==`string`&&du.proxyExcludedKeys.indexOf(r)===-1&&!Reflect.has(n,r)){if(t)throw Error(`Invalid Chai property: `+String(t)+`.`+r+`. See docs for proper usage of "`+String(t)+`".`);let e=null,i=4;throw Cd(n).forEach(function(t){if(!Object.prototype.hasOwnProperty(t)&&wd.indexOf(t)===-1){let n=Ed(r,t,i);n<i&&(e=t,i=n)}}),Error(e===null?`Invalid Chai property: `+r:`Invalid Chai property: `+r+`. Did you mean "`+e+`"?`)}return wd.indexOf(r)===-1&&!C(n,`lockSsfi`)&&C(n,`ssfi`,e),Reflect.get(n,r)},`proxyGetter`)}):e}S(Td,`proxify`);function Ed(e,t,n){if(Math.abs(e.length-t.length)>=n)return n;let r=[];for(let n=0;n<=e.length;n++)r[n]=Array(t.length+1).fill(0),r[n][0]=n;for(let e=0;e<t.length;e++)r[0][e]=e;for(let i=1;i<=e.length;i++){let a=e.charCodeAt(i-1);for(let e=1;e<=t.length;e++)Math.abs(i-e)>=n?r[i][e]=n:r[i][e]=Math.min(r[i-1][e]+1,r[i][e-1]+1,r[i-1][e-1]+(a===t.charCodeAt(e-1)?0:1))}return r[e.length][t.length]}S(Ed,`stringDistanceCapped`);function ef(e,t,n){let r=S(function(){C(this,`lockSsfi`)||C(this,`ssfi`,r);let e=n.apply(this,arguments);if(e!==void 0)return e;let t=new E;return mu(this,t),t},`methodWrapper`);Sd(r,t,!1),e[t]=Td(r,t),gd.dispatchEvent(new vd(`addMethod`,t,n))}S(ef,`addMethod`);function tf(e,t,n){let r=Object.getOwnPropertyDescriptor(e,t),i=S(function(){},`_super`);r&&typeof r.get==`function`&&(i=r.get),Object.defineProperty(e,t,{get:S(function e(){!yd()&&!C(this,`lockSsfi`)&&C(this,`ssfi`,e);let t=C(this,`lockSsfi`);C(this,`lockSsfi`,!0);let r=n(i).call(this);if(C(this,`lockSsfi`,t),r!==void 0)return r;let a=new E;return mu(this,a),a},`overwritingPropertyGetter`),configurable:!0})}S(tf,`overwriteProperty`);function nf(e,t,n){let r=e[t],i=S(function(){throw Error(String(t)+` is not a function`)},`_super`);r&&typeof r==`function`&&(i=r);function a(){C(this,`lockSsfi`)||C(this,`ssfi`,a);let e=C(this,`lockSsfi`);C(this,`lockSsfi`,!0);let t=n(i).apply(this,arguments);if(C(this,`lockSsfi`,e),t!==void 0)return t;let r=new E;return mu(this,r),r}S(a,`overwritingMethodWrapper`),Sd(a,String(t),!1),e[t]=Td(a,t)}S(nf,`overwriteMethod`);var rf=typeof Object.setPrototypeOf==`function`,af=S(function(){},`testFn`),of=Object.getOwnPropertyNames(af).filter(function(e){let t=Object.getOwnPropertyDescriptor(af,e);return typeof t!=`object`||!t.configurable}),sf=Function.prototype.call,cf=Function.prototype.apply,lf=class extends vd{constructor(e,t,n,r){super(e,t,n),this.chainingBehavior=r}};S(lf,`PluginAddChainableMethodEvent`);var uf=lf;function df(e,t,n,r){let i=e;typeof r!=`function`&&(r=S(function(){},`chainingBehavior`));let a={method:n,chainingBehavior:r};i.__methods||={},i.__methods[t]=a,Object.defineProperty(e,t,{get:S(function(){a.chainingBehavior.call(this);function n(...e){C(this,`lockSsfi`)||C(this,`ssfi`,n);let t=a.method.apply(this,e);if(t!==void 0)return t;let r=new E;return mu(this,r),r}if(S(n,`chainableMethodWrapper`),Sd(n,t,!0),rf){let e=Object.create(this);e.call=sf,e.apply=cf,Object.setPrototypeOf(n,e)}else Object.getOwnPropertyNames(e).forEach(function(t){if(of.indexOf(t)!==-1)return;let r=Object.getOwnPropertyDescriptor(e,t);r&&Object.defineProperty(n,t,r)});return mu(this,n),Td(n)},`chainableMethodGetter`),configurable:!0}),gd.dispatchEvent(new uf(`addChainableMethod`,t,n,r))}S(df,`addChainableMethod`);function ff(e,t,n,r){let i=e.__methods[t],a=i.chainingBehavior;i.chainingBehavior=S(function(){let e=r(a).call(this);if(e!==void 0)return e;let t=new E;return mu(this,t),t},`overwritingChainableMethodGetter`);let o=i.method;i.method=S(function(){let e=n(o).apply(this,arguments);if(e!==void 0)return e;let t=new E;return mu(this,t),t},`overwritingChainableMethodWrapper`)}S(ff,`overwriteChainableMethod`);function pf(e,t){return T(e)<T(t)?-1:1}S(pf,`compareByInspect`);function mf(e){return typeof Object.getOwnPropertySymbols==`function`?Object.getOwnPropertySymbols(e).filter(function(t){return Object.getOwnPropertyDescriptor(e,t)?.enumerable}):[]}S(mf,`getOwnEnumerablePropertySymbols`);function hf(e){return Object.keys(e).concat(mf(e))}S(hf,`getOwnEnumerableProperties`);var gf=Number.isNaN;function _f(e){let t=uc(e);return[`Array`,`Object`,`Function`].indexOf(t)!==-1}S(_f,`isObjectType`);function vf(e,t){let n=C(e,`operator`),r=C(e,`negate`),i=t[3],a=r?t[2]:t[1];if(n)return String(n);if(typeof a==`function`&&(a=a()),!(a||=``))return;let o=String(a);if(/\shave\s/.test(o))return;let s=_f(i);return/\snot\s/.test(o)?s?`notDeepStrictEqual`:`notStrictEqual`:s?`deepStrictEqual`:`strictEqual`}S(vf,`getOperator`);function yf(e){return e.name}S(yf,`getName`);function bf(e){return Object.prototype.toString.call(e)===`[object RegExp]`}S(bf,`isRegExp`);function xf(e){return[`Number`,`BigInt`].includes(uc(e))}S(xf,`isNumeric`);var{flag:D}=ec;[`to`,`be`,`been`,`is`,`and`,`has`,`have`,`with`,`that`,`which`,`at`,`of`,`same`,`but`,`does`,`still`,`also`].forEach(function(e){E.addProperty(e)}),E.addProperty(`not`,function(){D(this,`negate`,!0)}),E.addProperty(`deep`,function(){D(this,`deep`,!0)}),E.addProperty(`nested`,function(){D(this,`nested`,!0)}),E.addProperty(`own`,function(){D(this,`own`,!0)}),E.addProperty(`ordered`,function(){D(this,`ordered`,!0)}),E.addProperty(`any`,function(){D(this,`any`,!0),D(this,`all`,!1)}),E.addProperty(`all`,function(){D(this,`all`,!0),D(this,`any`,!1)});var Sf={function:[`function`,`asyncfunction`,`generatorfunction`,`asyncgeneratorfunction`],asyncfunction:[`asyncfunction`,`asyncgeneratorfunction`],generatorfunction:[`generatorfunction`,`asyncgeneratorfunction`],asyncgeneratorfunction:[`asyncgeneratorfunction`]};function Cf(e,t){t&&D(this,`message`,t),e=e.toLowerCase();let n=D(this,`object`),r=~[`a`,`e`,`i`,`o`,`u`].indexOf(e.charAt(0))?`an `:`a `,i=uc(n).toLowerCase();Sf.function.includes(e)?this.assert(Sf[e].includes(i),`expected #{this} to be `+r+e,`expected #{this} not to be `+r+e):this.assert(e===i,`expected #{this} to be `+r+e,`expected #{this} not to be `+r+e)}S(Cf,`an`),E.addChainableMethod(`an`,Cf),E.addChainableMethod(`a`,Cf);function wf(e,t){return gf(e)&&gf(t)||e===t}S(wf,`SameValueZero`);function Tf(){D(this,`contains`,!0)}S(Tf,`includeChainingBehavior`);function Ef(e,t){t&&D(this,`message`,t);let n=D(this,`object`),r=uc(n).toLowerCase(),i=D(this,`message`),a=D(this,`negate`),o=D(this,`ssfi`),s=D(this,`deep`),c=s?`deep `:``,l=s?D(this,`eql`):wf;i=i?i+`: `:``;let u=!1;switch(r){case`string`:u=n.indexOf(e)!==-1;break;case`weakset`:if(s)throw new w(i+`unable to use .deep.include with WeakSet`,void 0,o);u=n.has(e);break;case`map`:n.forEach(function(t){u||=l(t,e)});break;case`set`:s?n.forEach(function(t){u||=l(t,e)}):u=n.has(e);break;case`array`:u=s?n.some(function(t){return l(t,e)}):n.indexOf(e)!==-1;break;default:{if(e!==Object(e))throw new w(i+`the given combination of arguments (`+r+` and `+uc(e).toLowerCase()+`) is invalid for this assertion. You can use an array, a map, an object, a set, a string, or a weakset instead of a `+uc(e).toLowerCase(),void 0,o);let t=Object.keys(e),s=null,c=0;if(t.forEach(function(r){let i=new E(n);if(mu(this,i,!0),D(i,`lockSsfi`,!0),!a||t.length===1)i.property(r,e[r]);else try{i.property(r,e[r])}catch(e){if(!tc.compatibleConstructor(e,w))throw e;s===null&&(s=e),c++}},this),a&&t.length>1&&c===t.length)throw s;return}}this.assert(u,`expected #{this} to `+c+`include `+T(e),`expected #{this} to not `+c+`include `+T(e))}S(Ef,`include`),E.addChainableMethod(`include`,Ef,Tf),E.addChainableMethod(`contain`,Ef,Tf),E.addChainableMethod(`contains`,Ef,Tf),E.addChainableMethod(`includes`,Ef,Tf),E.addProperty(`ok`,function(){this.assert(D(this,`object`),`expected #{this} to be truthy`,`expected #{this} to be falsy`)}),E.addProperty(`true`,function(){this.assert(!0===D(this,`object`),`expected #{this} to be true`,`expected #{this} to be false`,!D(this,`negate`))}),E.addProperty(`numeric`,function(){let e=D(this,`object`);this.assert([`Number`,`BigInt`].includes(uc(e)),`expected #{this} to be numeric`,`expected #{this} to not be numeric`,!D(this,`negate`))}),E.addProperty(`callable`,function(){let e=D(this,`object`),t=D(this,`ssfi`),n=D(this,`message`),r=n?`${n}: `:``,i=D(this,`negate`),a=i?`${r}expected ${T(e)} not to be a callable function`:`${r}expected ${T(e)} to be a callable function`,o=[`Function`,`AsyncFunction`,`GeneratorFunction`,`AsyncGeneratorFunction`].includes(uc(e));if(o&&i||!o&&!i)throw new w(a,void 0,t)}),E.addProperty(`false`,function(){this.assert(!1===D(this,`object`),`expected #{this} to be false`,`expected #{this} to be true`,!!D(this,`negate`))}),E.addProperty(`null`,function(){this.assert(D(this,`object`)===null,`expected #{this} to be null`,`expected #{this} not to be null`)}),E.addProperty(`undefined`,function(){this.assert(D(this,`object`)===void 0,`expected #{this} to be undefined`,`expected #{this} not to be undefined`)}),E.addProperty(`NaN`,function(){this.assert(gf(D(this,`object`)),`expected #{this} to be NaN`,`expected #{this} not to be NaN`)});function ep(){let e=D(this,`object`);this.assert(e!=null,`expected #{this} to exist`,`expected #{this} to not exist`)}S(ep,`assertExist`),E.addProperty(`exist`,ep),E.addProperty(`exists`,ep),E.addProperty(`empty`,function(){let e=D(this,`object`),t=D(this,`ssfi`),n=D(this,`message`),r;switch(n=n?n+`: `:``,uc(e).toLowerCase()){case`array`:case`string`:r=e.length;break;case`map`:case`set`:r=e.size;break;case`weakmap`:case`weakset`:throw new w(n+`.empty was passed a weak collection`,void 0,t);case`function`:throw new w((n+`.empty was passed a function `+yf(e)).trim(),void 0,t);default:if(e!==Object(e))throw new w(n+`.empty was passed non-string primitive `+T(e),void 0,t);r=Object.keys(e).length}this.assert(r===0,`expected #{this} to be empty`,`expected #{this} not to be empty`)});function tp(){let e=uc(D(this,`object`));this.assert(e===`Arguments`,`expected #{this} to be arguments but got `+e,`expected #{this} to not be arguments`)}S(tp,`checkArguments`),E.addProperty(`arguments`,tp),E.addProperty(`Arguments`,tp);function np(e,t){t&&D(this,`message`,t);let n=D(this,`object`);if(D(this,`deep`)){let t=D(this,`lockSsfi`);D(this,`lockSsfi`,!0),this.eql(e),D(this,`lockSsfi`,t)}else this.assert(e===n,`expected #{this} to equal #{exp}`,`expected #{this} to not equal #{exp}`,e,this._obj,!0)}S(np,`assertEqual`),E.addMethod(`equal`,np),E.addMethod(`equals`,np),E.addMethod(`eq`,np);function rp(e,t){t&&D(this,`message`,t);let n=D(this,`eql`);this.assert(n(e,D(this,`object`)),`expected #{this} to deeply equal #{exp}`,`expected #{this} to not deeply equal #{exp}`,e,this._obj,!0)}S(rp,`assertEql`),E.addMethod(`eql`,rp),E.addMethod(`eqls`,rp);function ip(e,t){t&&D(this,`message`,t);let n=D(this,`object`),r=D(this,`doLength`),i=D(this,`message`),a=i?i+`: `:``,o=D(this,`ssfi`),s=uc(n).toLowerCase(),c=uc(e).toLowerCase();if(r&&s!==`map`&&s!==`set`&&new E(n,i,o,!0).to.have.property(`length`),!r&&s===`date`&&c!==`date`)throw new w(a+`the argument to above must be a date`,void 0,o);if(!xf(e)&&(r||xf(n)))throw new w(a+`the argument to above must be a number`,void 0,o);if(!r&&s!==`date`&&!xf(n)){let e=s===`string`?`'`+n+`'`:n;throw new w(a+`expected `+e+` to be a number or a date`,void 0,o)}if(r){let t=`length`,r;s===`map`||s===`set`?(t=`size`,r=n.size):r=n.length,this.assert(r>e,`expected #{this} to have a `+t+` above #{exp} but got #{act}`,`expected #{this} to not have a `+t+` above #{exp}`,e,r)}else this.assert(n>e,`expected #{this} to be above #{exp}`,`expected #{this} to be at most #{exp}`,e)}S(ip,`assertAbove`),E.addMethod(`above`,ip),E.addMethod(`gt`,ip),E.addMethod(`greaterThan`,ip);function ap(e,t){t&&D(this,`message`,t);let n=D(this,`object`),r=D(this,`doLength`),i=D(this,`message`),a=i?i+`: `:``,o=D(this,`ssfi`),s=uc(n).toLowerCase(),c=uc(e).toLowerCase(),l,u=!0;if(r&&s!==`map`&&s!==`set`&&new E(n,i,o,!0).to.have.property(`length`),!r&&s===`date`&&c!==`date`)l=a+`the argument to least must be a date`;else if(!xf(e)&&(r||xf(n)))l=a+`the argument to least must be a number`;else if(!r&&s!==`date`&&!xf(n)){let e=s===`string`?`'`+n+`'`:n;l=a+`expected `+e+` to be a number or a date`}else u=!1;if(u)throw new w(l,void 0,o);if(r){let t=`length`,r;s===`map`||s===`set`?(t=`size`,r=n.size):r=n.length,this.assert(r>=e,`expected #{this} to have a `+t+` at least #{exp} but got #{act}`,`expected #{this} to have a `+t+` below #{exp}`,e,r)}else this.assert(n>=e,`expected #{this} to be at least #{exp}`,`expected #{this} to be below #{exp}`,e)}S(ap,`assertLeast`),E.addMethod(`least`,ap),E.addMethod(`gte`,ap),E.addMethod(`greaterThanOrEqual`,ap);function op(e,t){t&&D(this,`message`,t);let n=D(this,`object`),r=D(this,`doLength`),i=D(this,`message`),a=i?i+`: `:``,o=D(this,`ssfi`),s=uc(n).toLowerCase(),c=uc(e).toLowerCase(),l,u=!0;if(r&&s!==`map`&&s!==`set`&&new E(n,i,o,!0).to.have.property(`length`),!r&&s===`date`&&c!==`date`)l=a+`the argument to below must be a date`;else if(!xf(e)&&(r||xf(n)))l=a+`the argument to below must be a number`;else if(!r&&s!==`date`&&!xf(n)){let e=s===`string`?`'`+n+`'`:n;l=a+`expected `+e+` to be a number or a date`}else u=!1;if(u)throw new w(l,void 0,o);if(r){let t=`length`,r;s===`map`||s===`set`?(t=`size`,r=n.size):r=n.length,this.assert(r<e,`expected #{this} to have a `+t+` below #{exp} but got #{act}`,`expected #{this} to not have a `+t+` below #{exp}`,e,r)}else this.assert(n<e,`expected #{this} to be below #{exp}`,`expected #{this} to be at least #{exp}`,e)}S(op,`assertBelow`),E.addMethod(`below`,op),E.addMethod(`lt`,op),E.addMethod(`lessThan`,op);function sp(e,t){t&&D(this,`message`,t);let n=D(this,`object`),r=D(this,`doLength`),i=D(this,`message`),a=i?i+`: `:``,o=D(this,`ssfi`),s=uc(n).toLowerCase(),c=uc(e).toLowerCase(),l,u=!0;if(r&&s!==`map`&&s!==`set`&&new E(n,i,o,!0).to.have.property(`length`),!r&&s===`date`&&c!==`date`)l=a+`the argument to most must be a date`;else if(!xf(e)&&(r||xf(n)))l=a+`the argument to most must be a number`;else if(!r&&s!==`date`&&!xf(n)){let e=s===`string`?`'`+n+`'`:n;l=a+`expected `+e+` to be a number or a date`}else u=!1;if(u)throw new w(l,void 0,o);if(r){let t=`length`,r;s===`map`||s===`set`?(t=`size`,r=n.size):r=n.length,this.assert(r<=e,`expected #{this} to have a `+t+` at most #{exp} but got #{act}`,`expected #{this} to have a `+t+` above #{exp}`,e,r)}else this.assert(n<=e,`expected #{this} to be at most #{exp}`,`expected #{this} to be above #{exp}`,e)}S(sp,`assertMost`),E.addMethod(`most`,sp),E.addMethod(`lte`,sp),E.addMethod(`lessThanOrEqual`,sp),E.addMethod(`within`,function(e,t,n){n&&D(this,`message`,n);let r=D(this,`object`),i=D(this,`doLength`),a=D(this,`message`),o=a?a+`: `:``,s=D(this,`ssfi`),c=uc(r).toLowerCase(),l=uc(e).toLowerCase(),u=uc(t).toLowerCase(),d,f=!0,p=l===`date`&&u===`date`?e.toISOString()+`..`+t.toISOString():e+`..`+t;if(i&&c!==`map`&&c!==`set`&&new E(r,a,s,!0).to.have.property(`length`),!i&&c===`date`&&(l!==`date`||u!==`date`))d=o+`the arguments to within must be dates`;else if((!xf(e)||!xf(t))&&(i||xf(r)))d=o+`the arguments to within must be numbers`;else if(!i&&c!==`date`&&!xf(r)){let e=c===`string`?`'`+r+`'`:r;d=o+`expected `+e+` to be a number or a date`}else f=!1;if(f)throw new w(d,void 0,s);if(i){let n=`length`,i;c===`map`||c===`set`?(n=`size`,i=r.size):i=r.length,this.assert(i>=e&&i<=t,`expected #{this} to have a `+n+` within `+p,`expected #{this} to not have a `+n+` within `+p)}else this.assert(r>=e&&r<=t,`expected #{this} to be within `+p,`expected #{this} to not be within `+p)});function cp(e,t){t&&D(this,`message`,t);let n=D(this,`object`),r=D(this,`ssfi`),i=D(this,`message`),a;try{a=n instanceof e}catch(t){throw t instanceof TypeError?(i=i?i+`: `:``,new w(i+`The instanceof assertion needs a constructor but `+uc(e)+` was given.`,void 0,r)):t}let o=yf(e);o??=`an unnamed constructor`,this.assert(a,`expected #{this} to be an instance of `+o,`expected #{this} to not be an instance of `+o)}S(cp,`assertInstanceOf`),E.addMethod(`instanceof`,cp),E.addMethod(`instanceOf`,cp);function lp(e,t,n){n&&D(this,`message`,n);let r=D(this,`nested`),i=D(this,`own`),a=D(this,`message`),o=D(this,`object`),s=D(this,`ssfi`),c=typeof e;if(a=a?a+`: `:``,r){if(c!==`string`)throw new w(a+`the argument to property must be a string when using nested syntax`,void 0,s)}else if(c!==`string`&&c!==`number`&&c!==`symbol`)throw new w(a+`the argument to property must be a string, number, or symbol`,void 0,s);if(r&&i)throw new w(a+`The "nested" and "own" flags cannot be combined.`,void 0,s);if(o==null)throw new w(a+`Target cannot be null or undefined.`,void 0,s);let l=D(this,`deep`),u=D(this,`negate`),d=r?md(o,e):null,f=r?d.value:o[e],p=l?D(this,`eql`):(e,t)=>e===t,m=``,h;l&&(m+=`deep `),i&&(m+=`own `),r&&(m+=`nested `),m+=`property `,h=i?Object.prototype.hasOwnProperty.call(o,e):r?d.exists:dd(o,e),u&&arguments.length!==1||this.assert(h,`expected #{this} to have `+m+T(e),`expected #{this} to not have `+m+T(e)),arguments.length>1&&this.assert(h&&p(t,f),`expected #{this} to have `+m+T(e)+` of #{exp}, but got #{act}`,`expected #{this} to not have `+m+T(e)+` of #{act}`,t,f),D(this,`object`,f)}S(lp,`assertProperty`),E.addMethod(`property`,lp);function up(e,t,n){D(this,`own`,!0),lp.apply(this,arguments)}S(up,`assertOwnProperty`),E.addMethod(`ownProperty`,up),E.addMethod(`haveOwnProperty`,up);function dp(e,t,n){typeof t==`string`&&(n=t,t=null),n&&D(this,`message`,n);let r=D(this,`object`),i=Object.getOwnPropertyDescriptor(Object(r),e),a=D(this,`eql`);i&&t?this.assert(a(t,i),`expected the own property descriptor for `+T(e)+` on #{this} to match `+T(t)+`, got `+T(i),`expected the own property descriptor for `+T(e)+` on #{this} to not match `+T(t),t,i,!0):this.assert(i,`expected #{this} to have an own property descriptor for `+T(e),`expected #{this} to not have an own property descriptor for `+T(e)),D(this,`object`,i)}S(dp,`assertOwnPropertyDescriptor`),E.addMethod(`ownPropertyDescriptor`,dp),E.addMethod(`haveOwnPropertyDescriptor`,dp);function fp(){D(this,`doLength`,!0)}S(fp,`assertLengthChain`);function pp(e,t){t&&D(this,`message`,t);let n=D(this,`object`),r=uc(n).toLowerCase(),i=D(this,`message`),a=D(this,`ssfi`),o=`length`,s;switch(r){case`map`:case`set`:o=`size`,s=n.size;break;default:new E(n,i,a,!0).to.have.property(`length`),s=n.length}this.assert(s==e,`expected #{this} to have a `+o+` of #{exp} but got #{act}`,`expected #{this} to not have a `+o+` of #{act}`,e,s)}S(pp,`assertLength`),E.addChainableMethod(`length`,pp,fp),E.addChainableMethod(`lengthOf`,pp,fp);function mp(e,t){t&&D(this,`message`,t);let n=D(this,`object`);this.assert(e.exec(n),`expected #{this} to match `+e,`expected #{this} not to match `+e)}S(mp,`assertMatch`),E.addMethod(`match`,mp),E.addMethod(`matches`,mp),E.addMethod(`string`,function(e,t){t&&D(this,`message`,t);let n=D(this,`object`);new E(n,D(this,`message`),D(this,`ssfi`),!0).is.a(`string`),this.assert(~n.indexOf(e),`expected #{this} to contain `+T(e),`expected #{this} to not contain `+T(e))});function hp(e){let t=D(this,`object`),n=uc(t),r=uc(e),i=D(this,`ssfi`),a=D(this,`deep`),o,s=``,c,l=!0,u=D(this,`message`);u=u?u+`: `:``;let d=u+`when testing keys against an object or an array you must give a single Array|Object|String argument or multiple String arguments`;if(n===`Map`||n===`Set`)s=a?`deeply `:``,c=[],t.forEach(function(e,t){c.push(t)}),r!==`Array`&&(e=Array.prototype.slice.call(arguments));else{switch(c=hf(t),r){case`Array`:if(arguments.length>1)throw new w(d,void 0,i);break;case`Object`:if(arguments.length>1)throw new w(d,void 0,i);e=Object.keys(e);break;default:e=Array.prototype.slice.call(arguments)}e=e.map(function(e){return typeof e==`symbol`?e:String(e)})}if(!e.length)throw new w(u+`keys required`,void 0,i);let f=e.length,p=D(this,`any`),m=D(this,`all`),h=e,g=a?D(this,`eql`):(e,t)=>e===t;!p&&!m&&(m=!0);let _=[...new Set(h)];if(p&&(l=_.some(function(e){return c.some(function(t){return g(e,t)})})),m&&(l=_.every(function(e){return c.some(function(t){return g(e,t)})}),D(this,`contains`)||(l&&=_.length==c.length)),f>1){e=e.map(function(e){return T(e)});let t=e.pop();m&&(o=e.join(`, `)+`, and `+t),p&&(o=e.join(`, `)+`, or `+t)}else o=T(e[0]);o=(f>1?`keys `:`key `)+o,o=(D(this,`contains`)?`contain `:`have `)+o,this.assert(l,`expected #{this} to `+s+o,`expected #{this} to not `+s+o,h.slice(0).sort(pf),c.sort(pf),!0)}S(hp,`assertKeys`),E.addMethod(`keys`,hp),E.addMethod(`key`,hp);function gp(e,t,n){n&&D(this,`message`,n);let r=D(this,`object`),i=D(this,`ssfi`),a=D(this,`message`),o=D(this,`negate`)||!1;new E(r,a,i,!0).is.a(`function`),(bf(e)||typeof e==`string`)&&(t=e,e=null);let s,c=!1;try{r()}catch(e){c=!0,s=e}let l=e===void 0&&t===void 0,u=!!(e&&t),d=!1,f=!1;if(l||!l&&!o){let t=`an error`;e instanceof Error?t=`#{exp}`:e&&(t=tc.getConstructorName(e));let n=s;if(s instanceof Error)n=s.toString();else if(typeof s==`string`)n=s;else if(s&&(typeof s==`object`||typeof s==`function`))try{n=tc.getConstructorName(s)}catch{}this.assert(c,`expected #{this} to throw `+t,`expected #{this} to not throw an error but #{act} was thrown`,e&&e.toString(),n)}if(e&&s&&(e instanceof Error&&tc.compatibleInstance(s,e)===o&&(u&&o?d=!0:this.assert(o,`expected #{this} to throw #{exp} but #{act} was thrown`,`expected #{this} to not throw #{exp}`+(s&&!o?` but #{act} was thrown`:``),e.toString(),s.toString())),tc.compatibleConstructor(s,e)===o&&(u&&o?d=!0:this.assert(o,`expected #{this} to throw #{exp} but #{act} was thrown`,`expected #{this} to not throw #{exp}`+(s?` but #{act} was thrown`:``),e instanceof Error?e.toString():e&&tc.getConstructorName(e),s instanceof Error?s.toString():s&&tc.getConstructorName(s)))),s&&t!=null){let e=`including`;bf(t)&&(e=`matching`),tc.compatibleMessage(s,t)===o&&(u&&o?f=!0:this.assert(o,`expected #{this} to throw error `+e+` #{exp} but got #{act}`,`expected #{this} to throw error not `+e+` #{exp}`,t,tc.getMessage(s)))}d&&f&&this.assert(o,`expected #{this} to throw #{exp} but #{act} was thrown`,`expected #{this} to not throw #{exp}`+(s?` but #{act} was thrown`:``),e instanceof Error?e.toString():e&&tc.getConstructorName(e),s instanceof Error?s.toString():s&&tc.getConstructorName(s)),D(this,`object`,s)}S(gp,`assertThrows`),E.addMethod(`throw`,gp),E.addMethod(`throws`,gp),E.addMethod(`Throw`,gp);function _p(e,t){t&&D(this,`message`,t);let n=D(this,`object`),r=D(this,`itself`),i=typeof n==`function`&&!r?n.prototype[e]:n[e];this.assert(typeof i==`function`,`expected #{this} to respond to `+T(e),`expected #{this} to not respond to `+T(e))}S(_p,`respondTo`),E.addMethod(`respondTo`,_p),E.addMethod(`respondsTo`,_p),E.addProperty(`itself`,function(){D(this,`itself`,!0)});function vp(e,t){t&&D(this,`message`,t);let n=e(D(this,`object`));this.assert(n,`expected #{this} to satisfy `+fu(e),`expected #{this} to not satisfy`+fu(e),!D(this,`negate`),n)}S(vp,`satisfy`),E.addMethod(`satisfy`,vp),E.addMethod(`satisfies`,vp);function yp(e,t,n){n&&D(this,`message`,n);let r=D(this,`object`),i=D(this,`message`),a=D(this,`ssfi`);new E(r,i,a,!0).is.numeric;let o="A `delta` value is required for `closeTo`";if(t==null||(new E(t,i,a,!0).is.numeric,o="A `expected` value is required for `closeTo`",e==null))throw new w(i?`${i}: ${o}`:o,void 0,a);new E(e,i,a,!0).is.numeric;let s=S(e=>e<0?-e:e,`abs`),c=S(e=>parseFloat(parseFloat(e).toPrecision(12)),`strip`);this.assert(c(s(r-e))<=t,`expected #{this} to be close to `+e+` +/- `+t,`expected #{this} not to be close to `+e+` +/- `+t)}S(yp,`closeTo`),E.addMethod(`closeTo`,yp),E.addMethod(`approximately`,yp);function bp(e,t,n,r,i){let a=Array.from(t),o=Array.from(e);if(!r){if(o.length!==a.length)return!1;a=a.slice()}return o.every(function(e,t){if(i)return n?n(e,a[t]):e===a[t];if(!n){let t=a.indexOf(e);return t!==-1&&(r||a.splice(t,1),!0)}return a.some(function(t,i){return n(e,t)?(r||a.splice(i,1),!0):!1})})}S(bp,`isSubsetOf`),E.addMethod(`members`,function(e,t){t&&D(this,`message`,t);let n=D(this,`object`),r=D(this,`message`),i=D(this,`ssfi`);new E(n,r,i,!0).to.be.iterable,new E(e,r,i,!0).to.be.iterable;let a=D(this,`contains`),o=D(this,`ordered`),s,c,l;a?(s=o?`an ordered superset`:`a superset`,c=`expected #{this} to be `+s+` of #{exp}`,l=`expected #{this} to not be `+s+` of #{exp}`):(s=o?`ordered members`:`members`,c=`expected #{this} to have the same `+s+` as #{exp}`,l=`expected #{this} to not have the same `+s+` as #{exp}`);let u=D(this,`deep`)?D(this,`eql`):void 0;this.assert(bp(e,n,u,a,o),c,l,e,n,!0)}),E.addProperty(`iterable`,function(e){e&&D(this,`message`,e);let t=D(this,`object`);this.assert(t!=null&&typeof t[Symbol.iterator]==`function`,`expected #{this} to be an iterable`,`expected #{this} to not be an iterable`,t)});function xp(e,t){t&&D(this,`message`,t);let n=D(this,`object`),r=D(this,`message`),i=D(this,`ssfi`),a=D(this,`contains`),o=D(this,`deep`),s=D(this,`eql`);new E(e,r,i,!0).to.be.an(`array`),a?this.assert(e.some(function(e){return n.indexOf(e)>-1||o&&Array.isArray(n)&&n.some(function(t){return s(t,e)})}),`expected #{this} to `+(o?`deeply `:``)+`contain one of #{exp}`,`expected #{this} to not `+(o?`deeply `:``)+`contain one of #{exp}`,e,n):o?this.assert(e.some(function(e){return s(n,e)}),`expected #{this} to deeply equal one of #{exp}`,`expected #{this} to not deeply equal one of #{exp}`,e,n):this.assert(e.indexOf(n)>-1,`expected #{this} to be one of #{exp}`,`expected #{this} to not be one of #{exp}`,e,n)}S(xp,`oneOf`),E.addMethod(`oneOf`,xp);function Sp(e,t,n){n&&D(this,`message`,n);let r=D(this,`object`),i=D(this,`message`),a=D(this,`ssfi`),o;new E(r,i,a,!0).is.a(`function`),t==null?(new E(e,i,a,!0).is.a(`function`),o=e()):(new E(e,i,a,!0).to.have.property(t),o=e[t]),r();let s=t==null?e():e[t],c=t==null?o:`.`+t;D(this,`deltaMsgObj`,c),D(this,`initialDeltaValue`,o),D(this,`finalDeltaValue`,s),D(this,`deltaBehavior`,`change`),D(this,`realDelta`,s!==o),this.assert(o!==s,`expected `+c+` to change`,`expected `+c+` to not change`)}S(Sp,`assertChanges`),E.addMethod(`change`,Sp),E.addMethod(`changes`,Sp);function Cp(e,t,n){n&&D(this,`message`,n);let r=D(this,`object`),i=D(this,`message`),a=D(this,`ssfi`),o;new E(r,i,a,!0).is.a(`function`),t==null?(new E(e,i,a,!0).is.a(`function`),o=e()):(new E(e,i,a,!0).to.have.property(t),o=e[t]),new E(o,i,a,!0).is.a(`number`),r();let s=t==null?e():e[t],c=t==null?o:`.`+t;D(this,`deltaMsgObj`,c),D(this,`initialDeltaValue`,o),D(this,`finalDeltaValue`,s),D(this,`deltaBehavior`,`increase`),D(this,`realDelta`,s-o),this.assert(s-o>0,`expected `+c+` to increase`,`expected `+c+` to not increase`)}S(Cp,`assertIncreases`),E.addMethod(`increase`,Cp),E.addMethod(`increases`,Cp);function wp(e,t,n){n&&D(this,`message`,n);let r=D(this,`object`),i=D(this,`message`),a=D(this,`ssfi`),o;new E(r,i,a,!0).is.a(`function`),t==null?(new E(e,i,a,!0).is.a(`function`),o=e()):(new E(e,i,a,!0).to.have.property(t),o=e[t]),new E(o,i,a,!0).is.a(`number`),r();let s=t==null?e():e[t],c=t==null?o:`.`+t;D(this,`deltaMsgObj`,c),D(this,`initialDeltaValue`,o),D(this,`finalDeltaValue`,s),D(this,`deltaBehavior`,`decrease`),D(this,`realDelta`,o-s),this.assert(s-o<0,`expected `+c+` to decrease`,`expected `+c+` to not decrease`)}S(wp,`assertDecreases`),E.addMethod(`decrease`,wp),E.addMethod(`decreases`,wp);function Tp(e,t){t&&D(this,`message`,t);let n=D(this,`deltaMsgObj`),r=D(this,`initialDeltaValue`),i=D(this,`finalDeltaValue`),a=D(this,`deltaBehavior`),o=D(this,`realDelta`),s;s=a===`change`?Math.abs(i-r)===Math.abs(e):o===Math.abs(e),this.assert(s,`expected `+n+` to `+a+` by `+e,`expected `+n+` to not `+a+` by `+e)}S(Tp,`assertDelta`),E.addMethod(`by`,Tp),E.addProperty(`extensible`,function(){let e=D(this,`object`),t=e===Object(e)&&Object.isExtensible(e);this.assert(t,`expected #{this} to be extensible`,`expected #{this} to not be extensible`)}),E.addProperty(`sealed`,function(){let e=D(this,`object`),t=e!==Object(e)||Object.isSealed(e);this.assert(t,`expected #{this} to be sealed`,`expected #{this} to not be sealed`)}),E.addProperty(`frozen`,function(){let e=D(this,`object`),t=e!==Object(e)||Object.isFrozen(e);this.assert(t,`expected #{this} to be frozen`,`expected #{this} to not be frozen`)}),E.addProperty(`finite`,function(e){let t=D(this,`object`);this.assert(typeof t==`number`&&isFinite(t),`expected #{this} to be a finite number`,`expected #{this} to not be a finite number`)});function Ep(e,t){return e===t?!0:typeof t==typeof e?typeof e!=`object`||!e?e===t:t?Array.isArray(e)?Array.isArray(t)?e.every(function(e){return t.some(function(t){return Ep(e,t)})}):!1:e instanceof Date?t instanceof Date&&e.getTime()===t.getTime():Object.keys(e).every(function(n){let r=e[n],i=t[n];return typeof r==`object`&&r&&i!==null?Ep(r,i):typeof r==`function`?r(i):i===r}):!1:!1}S(Ep,`compareSubset`),E.addMethod(`containSubset`,function(e){let t=C(this,`object`),n=du.showDiff;this.assert(Ep(e,t),`expected #{act} to contain subset #{exp}`,`expected #{act} to not contain subset #{exp}`,e,t,n)});function em(e,t){return new E(e,t)}S(em,`expect`),em.fail=function(e,t,n,r){let i=n;throw arguments.length<2&&(i=e,e=void 0),new w(i||`expect.fail()`,{actual:e,expected:t,operator:r},em.fail)};var tm={};Ts(tm,{Should:()=>im,should:()=>rm});function nm(){function e(){return this instanceof String||this instanceof Number||this instanceof Boolean||typeof Symbol==`function`&&this instanceof Symbol||typeof BigInt==`function`&&this instanceof BigInt?new E(this.valueOf(),null,e):new E(this,null,e)}S(e,`shouldGetter`);function t(e){Object.defineProperty(this,"should",{value:e,enumerable:!0,configurable:!0,writable:!0})}S(t,`shouldSetter`),Object.defineProperty(Object.prototype,"should",{set:t,get:e,configurable:!0});let n={};return n.fail=function(e,t,r,i){throw arguments.length<2&&(r=e,e=void 0),r||=`should.fail()`,new w(r,{actual:e,expected:t,operator:i},n.fail)},n.equal=function(e,t,n){new E(e,n).to.equal(t)},n.Throw=function(e,t,n,r){new E(e,r).to.Throw(t,n)},n.exist=function(e,t){new E(e,t).to.exist},n.not={},n.not.equal=function(e,t,n){new E(e,n).to.not.equal(t)},n.not.Throw=function(e,t,n,r){new E(e,r).to.not.Throw(t,n)},n.not.exist=function(e,t){new E(e,t).to.not.exist},n.throw=n.Throw,n.not.throw=n.not.Throw,n}S(nm,`loadShould`);var rm=nm,im=nm;function O(e,t){new E(null,null,O,!0).assert(e,t,`[ negation message unavailable ]`)}S(O,`assert`),O.fail=function(e,t,n,r){throw arguments.length<2&&(n=e,e=void 0),n||=`assert.fail()`,new w(n,{actual:e,expected:t,operator:r},O.fail)},O.isOk=function(e,t){new E(e,t,O.isOk,!0).is.ok},O.isNotOk=function(e,t){new E(e,t,O.isNotOk,!0).is.not.ok},O.equal=function(e,t,n){let r=new E(e,n,O.equal,!0);r.assert(t==C(r,`object`),`expected #{this} to equal #{exp}`,`expected #{this} to not equal #{act}`,t,e,!0)},O.notEqual=function(e,t,n){let r=new E(e,n,O.notEqual,!0);r.assert(t!=C(r,`object`),`expected #{this} to not equal #{exp}`,`expected #{this} to equal #{act}`,t,e,!0)},O.strictEqual=function(e,t,n){new E(e,n,O.strictEqual,!0).to.equal(t)},O.notStrictEqual=function(e,t,n){new E(e,n,O.notStrictEqual,!0).to.not.equal(t)},O.deepEqual=O.deepStrictEqual=function(e,t,n){new E(e,n,O.deepEqual,!0).to.eql(t)},O.notDeepEqual=function(e,t,n){new E(e,n,O.notDeepEqual,!0).to.not.eql(t)},O.isAbove=function(e,t,n){new E(e,n,O.isAbove,!0).to.be.above(t)},O.isAtLeast=function(e,t,n){new E(e,n,O.isAtLeast,!0).to.be.least(t)},O.isBelow=function(e,t,n){new E(e,n,O.isBelow,!0).to.be.below(t)},O.isAtMost=function(e,t,n){new E(e,n,O.isAtMost,!0).to.be.most(t)},O.isTrue=function(e,t){new E(e,t,O.isTrue,!0).is.true},O.isNotTrue=function(e,t){new E(e,t,O.isNotTrue,!0).to.not.equal(!0)},O.isFalse=function(e,t){new E(e,t,O.isFalse,!0).is.false},O.isNotFalse=function(e,t){new E(e,t,O.isNotFalse,!0).to.not.equal(!1)},O.isNull=function(e,t){new E(e,t,O.isNull,!0).to.equal(null)},O.isNotNull=function(e,t){new E(e,t,O.isNotNull,!0).to.not.equal(null)},O.isNaN=function(e,t){new E(e,t,O.isNaN,!0).to.be.NaN},O.isNotNaN=function(e,t){new E(e,t,O.isNotNaN,!0).not.to.be.NaN},O.exists=function(e,t){new E(e,t,O.exists,!0).to.exist},O.notExists=function(e,t){new E(e,t,O.notExists,!0).to.not.exist},O.isUndefined=function(e,t){new E(e,t,O.isUndefined,!0).to.equal(void 0)},O.isDefined=function(e,t){new E(e,t,O.isDefined,!0).to.not.equal(void 0)},O.isCallable=function(e,t){new E(e,t,O.isCallable,!0).is.callable},O.isNotCallable=function(e,t){new E(e,t,O.isNotCallable,!0).is.not.callable},O.isObject=function(e,t){new E(e,t,O.isObject,!0).to.be.a(`object`)},O.isNotObject=function(e,t){new E(e,t,O.isNotObject,!0).to.not.be.a(`object`)},O.isArray=function(e,t){new E(e,t,O.isArray,!0).to.be.an(`array`)},O.isNotArray=function(e,t){new E(e,t,O.isNotArray,!0).to.not.be.an(`array`)},O.isString=function(e,t){new E(e,t,O.isString,!0).to.be.a(`string`)},O.isNotString=function(e,t){new E(e,t,O.isNotString,!0).to.not.be.a(`string`)},O.isNumber=function(e,t){new E(e,t,O.isNumber,!0).to.be.a(`number`)},O.isNotNumber=function(e,t){new E(e,t,O.isNotNumber,!0).to.not.be.a(`number`)},O.isNumeric=function(e,t){new E(e,t,O.isNumeric,!0).is.numeric},O.isNotNumeric=function(e,t){new E(e,t,O.isNotNumeric,!0).is.not.numeric},O.isFinite=function(e,t){new E(e,t,O.isFinite,!0).to.be.finite},O.isBoolean=function(e,t){new E(e,t,O.isBoolean,!0).to.be.a(`boolean`)},O.isNotBoolean=function(e,t){new E(e,t,O.isNotBoolean,!0).to.not.be.a(`boolean`)},O.typeOf=function(e,t,n){new E(e,n,O.typeOf,!0).to.be.a(t)},O.notTypeOf=function(e,t,n){new E(e,n,O.notTypeOf,!0).to.not.be.a(t)},O.instanceOf=function(e,t,n){new E(e,n,O.instanceOf,!0).to.be.instanceOf(t)},O.notInstanceOf=function(e,t,n){new E(e,n,O.notInstanceOf,!0).to.not.be.instanceOf(t)},O.include=function(e,t,n){new E(e,n,O.include,!0).include(t)},O.notInclude=function(e,t,n){new E(e,n,O.notInclude,!0).not.include(t)},O.deepInclude=function(e,t,n){new E(e,n,O.deepInclude,!0).deep.include(t)},O.notDeepInclude=function(e,t,n){new E(e,n,O.notDeepInclude,!0).not.deep.include(t)},O.nestedInclude=function(e,t,n){new E(e,n,O.nestedInclude,!0).nested.include(t)},O.notNestedInclude=function(e,t,n){new E(e,n,O.notNestedInclude,!0).not.nested.include(t)},O.deepNestedInclude=function(e,t,n){new E(e,n,O.deepNestedInclude,!0).deep.nested.include(t)},O.notDeepNestedInclude=function(e,t,n){new E(e,n,O.notDeepNestedInclude,!0).not.deep.nested.include(t)},O.ownInclude=function(e,t,n){new E(e,n,O.ownInclude,!0).own.include(t)},O.notOwnInclude=function(e,t,n){new E(e,n,O.notOwnInclude,!0).not.own.include(t)},O.deepOwnInclude=function(e,t,n){new E(e,n,O.deepOwnInclude,!0).deep.own.include(t)},O.notDeepOwnInclude=function(e,t,n){new E(e,n,O.notDeepOwnInclude,!0).not.deep.own.include(t)},O.match=function(e,t,n){new E(e,n,O.match,!0).to.match(t)},O.notMatch=function(e,t,n){new E(e,n,O.notMatch,!0).to.not.match(t)},O.property=function(e,t,n){new E(e,n,O.property,!0).to.have.property(t)},O.notProperty=function(e,t,n){new E(e,n,O.notProperty,!0).to.not.have.property(t)},O.propertyVal=function(e,t,n,r){new E(e,r,O.propertyVal,!0).to.have.property(t,n)},O.notPropertyVal=function(e,t,n,r){new E(e,r,O.notPropertyVal,!0).to.not.have.property(t,n)},O.deepPropertyVal=function(e,t,n,r){new E(e,r,O.deepPropertyVal,!0).to.have.deep.property(t,n)},O.notDeepPropertyVal=function(e,t,n,r){new E(e,r,O.notDeepPropertyVal,!0).to.not.have.deep.property(t,n)},O.ownProperty=function(e,t,n){new E(e,n,O.ownProperty,!0).to.have.own.property(t)},O.notOwnProperty=function(e,t,n){new E(e,n,O.notOwnProperty,!0).to.not.have.own.property(t)},O.ownPropertyVal=function(e,t,n,r){new E(e,r,O.ownPropertyVal,!0).to.have.own.property(t,n)},O.notOwnPropertyVal=function(e,t,n,r){new E(e,r,O.notOwnPropertyVal,!0).to.not.have.own.property(t,n)},O.deepOwnPropertyVal=function(e,t,n,r){new E(e,r,O.deepOwnPropertyVal,!0).to.have.deep.own.property(t,n)},O.notDeepOwnPropertyVal=function(e,t,n,r){new E(e,r,O.notDeepOwnPropertyVal,!0).to.not.have.deep.own.property(t,n)},O.nestedProperty=function(e,t,n){new E(e,n,O.nestedProperty,!0).to.have.nested.property(t)},O.notNestedProperty=function(e,t,n){new E(e,n,O.notNestedProperty,!0).to.not.have.nested.property(t)},O.nestedPropertyVal=function(e,t,n,r){new E(e,r,O.nestedPropertyVal,!0).to.have.nested.property(t,n)},O.notNestedPropertyVal=function(e,t,n,r){new E(e,r,O.notNestedPropertyVal,!0).to.not.have.nested.property(t,n)},O.deepNestedPropertyVal=function(e,t,n,r){new E(e,r,O.deepNestedPropertyVal,!0).to.have.deep.nested.property(t,n)},O.notDeepNestedPropertyVal=function(e,t,n,r){new E(e,r,O.notDeepNestedPropertyVal,!0).to.not.have.deep.nested.property(t,n)},O.lengthOf=function(e,t,n){new E(e,n,O.lengthOf,!0).to.have.lengthOf(t)},O.hasAnyKeys=function(e,t,n){new E(e,n,O.hasAnyKeys,!0).to.have.any.keys(t)},O.hasAllKeys=function(e,t,n){new E(e,n,O.hasAllKeys,!0).to.have.all.keys(t)},O.containsAllKeys=function(e,t,n){new E(e,n,O.containsAllKeys,!0).to.contain.all.keys(t)},O.doesNotHaveAnyKeys=function(e,t,n){new E(e,n,O.doesNotHaveAnyKeys,!0).to.not.have.any.keys(t)},O.doesNotHaveAllKeys=function(e,t,n){new E(e,n,O.doesNotHaveAllKeys,!0).to.not.have.all.keys(t)},O.hasAnyDeepKeys=function(e,t,n){new E(e,n,O.hasAnyDeepKeys,!0).to.have.any.deep.keys(t)},O.hasAllDeepKeys=function(e,t,n){new E(e,n,O.hasAllDeepKeys,!0).to.have.all.deep.keys(t)},O.containsAllDeepKeys=function(e,t,n){new E(e,n,O.containsAllDeepKeys,!0).to.contain.all.deep.keys(t)},O.doesNotHaveAnyDeepKeys=function(e,t,n){new E(e,n,O.doesNotHaveAnyDeepKeys,!0).to.not.have.any.deep.keys(t)},O.doesNotHaveAllDeepKeys=function(e,t,n){new E(e,n,O.doesNotHaveAllDeepKeys,!0).to.not.have.all.deep.keys(t)},O.throws=function(e,t,n,r){return(typeof t==`string`||t instanceof RegExp)&&(n=t,t=null),C(new E(e,r,O.throws,!0).to.throw(t,n),`object`)},O.doesNotThrow=function(e,t,n,r){(typeof t==`string`||t instanceof RegExp)&&(n=t,t=null),new E(e,r,O.doesNotThrow,!0).to.not.throw(t,n)},O.operator=function(e,t,n,r){let i;switch(t){case`==`:i=e==n;break;case`===`:i=e===n;break;case`>`:i=e>n;break;case`>=`:i=e>=n;break;case`<`:i=e<n;break;case`<=`:i=e<=n;break;case`!=`:i=e!=n;break;case`!==`:i=e!==n;break;default:throw r&&=r+`: `,new w(r+`Invalid operator "`+t+`"`,void 0,O.operator)}let a=new E(i,r,O.operator,!0);a.assert(!0===C(a,`object`),`expected `+T(e)+` to be `+t+` `+T(n),`expected `+T(e)+` to not be `+t+` `+T(n))},O.closeTo=function(e,t,n,r){new E(e,r,O.closeTo,!0).to.be.closeTo(t,n)},O.approximately=function(e,t,n,r){new E(e,r,O.approximately,!0).to.be.approximately(t,n)},O.sameMembers=function(e,t,n){new E(e,n,O.sameMembers,!0).to.have.same.members(t)},O.notSameMembers=function(e,t,n){new E(e,n,O.notSameMembers,!0).to.not.have.same.members(t)},O.sameDeepMembers=function(e,t,n){new E(e,n,O.sameDeepMembers,!0).to.have.same.deep.members(t)},O.notSameDeepMembers=function(e,t,n){new E(e,n,O.notSameDeepMembers,!0).to.not.have.same.deep.members(t)},O.sameOrderedMembers=function(e,t,n){new E(e,n,O.sameOrderedMembers,!0).to.have.same.ordered.members(t)},O.notSameOrderedMembers=function(e,t,n){new E(e,n,O.notSameOrderedMembers,!0).to.not.have.same.ordered.members(t)},O.sameDeepOrderedMembers=function(e,t,n){new E(e,n,O.sameDeepOrderedMembers,!0).to.have.same.deep.ordered.members(t)},O.notSameDeepOrderedMembers=function(e,t,n){new E(e,n,O.notSameDeepOrderedMembers,!0).to.not.have.same.deep.ordered.members(t)},O.includeMembers=function(e,t,n){new E(e,n,O.includeMembers,!0).to.include.members(t)},O.notIncludeMembers=function(e,t,n){new E(e,n,O.notIncludeMembers,!0).to.not.include.members(t)},O.includeDeepMembers=function(e,t,n){new E(e,n,O.includeDeepMembers,!0).to.include.deep.members(t)},O.notIncludeDeepMembers=function(e,t,n){new E(e,n,O.notIncludeDeepMembers,!0).to.not.include.deep.members(t)},O.includeOrderedMembers=function(e,t,n){new E(e,n,O.includeOrderedMembers,!0).to.include.ordered.members(t)},O.notIncludeOrderedMembers=function(e,t,n){new E(e,n,O.notIncludeOrderedMembers,!0).to.not.include.ordered.members(t)},O.includeDeepOrderedMembers=function(e,t,n){new E(e,n,O.includeDeepOrderedMembers,!0).to.include.deep.ordered.members(t)},O.notIncludeDeepOrderedMembers=function(e,t,n){new E(e,n,O.notIncludeDeepOrderedMembers,!0).to.not.include.deep.ordered.members(t)},O.oneOf=function(e,t,n){new E(e,n,O.oneOf,!0).to.be.oneOf(t)},O.isIterable=function(e,t){if(e==null||typeof e[Symbol.iterator]!=`function`)throw t=t?`${t} expected ${T(e)} to be an iterable`:`expected ${T(e)} to be an iterable`,new w(t,void 0,O.isIterable)},O.changes=function(e,t,n,r){arguments.length===3&&typeof t==`function`&&(r=n,n=null),new E(e,r,O.changes,!0).to.change(t,n)},O.changesBy=function(e,t,n,r,i){if(arguments.length===4&&typeof t==`function`){let e=r;r=n,i=e}else arguments.length===3&&(r=n,n=null);new E(e,i,O.changesBy,!0).to.change(t,n).by(r)},O.doesNotChange=function(e,t,n,r){return arguments.length===3&&typeof t==`function`&&(r=n,n=null),new E(e,r,O.doesNotChange,!0).to.not.change(t,n)},O.changesButNotBy=function(e,t,n,r,i){if(arguments.length===4&&typeof t==`function`){let e=r;r=n,i=e}else arguments.length===3&&(r=n,n=null);new E(e,i,O.changesButNotBy,!0).to.change(t,n).but.not.by(r)},O.increases=function(e,t,n,r){return arguments.length===3&&typeof t==`function`&&(r=n,n=null),new E(e,r,O.increases,!0).to.increase(t,n)},O.increasesBy=function(e,t,n,r,i){if(arguments.length===4&&typeof t==`function`){let e=r;r=n,i=e}else arguments.length===3&&(r=n,n=null);new E(e,i,O.increasesBy,!0).to.increase(t,n).by(r)},O.doesNotIncrease=function(e,t,n,r){return arguments.length===3&&typeof t==`function`&&(r=n,n=null),new E(e,r,O.doesNotIncrease,!0).to.not.increase(t,n)},O.increasesButNotBy=function(e,t,n,r,i){if(arguments.length===4&&typeof t==`function`){let e=r;r=n,i=e}else arguments.length===3&&(r=n,n=null);new E(e,i,O.increasesButNotBy,!0).to.increase(t,n).but.not.by(r)},O.decreases=function(e,t,n,r){return arguments.length===3&&typeof t==`function`&&(r=n,n=null),new E(e,r,O.decreases,!0).to.decrease(t,n)},O.decreasesBy=function(e,t,n,r,i){if(arguments.length===4&&typeof t==`function`){let e=r;r=n,i=e}else arguments.length===3&&(r=n,n=null);new E(e,i,O.decreasesBy,!0).to.decrease(t,n).by(r)},O.doesNotDecrease=function(e,t,n,r){return arguments.length===3&&typeof t==`function`&&(r=n,n=null),new E(e,r,O.doesNotDecrease,!0).to.not.decrease(t,n)},O.doesNotDecreaseBy=function(e,t,n,r,i){if(arguments.length===4&&typeof t==`function`){let e=r;r=n,i=e}else arguments.length===3&&(r=n,n=null);return new E(e,i,O.doesNotDecreaseBy,!0).to.not.decrease(t,n).by(r)},O.decreasesButNotBy=function(e,t,n,r,i){if(arguments.length===4&&typeof t==`function`){let e=r;r=n,i=e}else arguments.length===3&&(r=n,n=null);new E(e,i,O.decreasesButNotBy,!0).to.decrease(t,n).but.not.by(r)},O.ifError=function(e){if(e)throw e},O.isExtensible=function(e,t){new E(e,t,O.isExtensible,!0).to.be.extensible},O.isNotExtensible=function(e,t){new E(e,t,O.isNotExtensible,!0).to.not.be.extensible},O.isSealed=function(e,t){new E(e,t,O.isSealed,!0).to.be.sealed},O.isNotSealed=function(e,t){new E(e,t,O.isNotSealed,!0).to.not.be.sealed},O.isFrozen=function(e,t){new E(e,t,O.isFrozen,!0).to.be.frozen},O.isNotFrozen=function(e,t){new E(e,t,O.isNotFrozen,!0).to.not.be.frozen},O.isEmpty=function(e,t){new E(e,t,O.isEmpty,!0).to.be.empty},O.isNotEmpty=function(e,t){new E(e,t,O.isNotEmpty,!0).to.not.be.empty},O.containsSubset=function(e,t,n){new E(e,n).to.containSubset(t)},O.doesNotContainSubset=function(e,t,n){new E(e,n).to.not.containSubset(t)};for(let[e,t]of[[`isOk`,`ok`],[`isNotOk`,`notOk`],[`throws`,`throw`],[`throws`,`Throw`],[`isExtensible`,`extensible`],[`isNotExtensible`,`notExtensible`],[`isSealed`,`sealed`],[`isNotSealed`,`notSealed`],[`isFrozen`,`frozen`],[`isNotFrozen`,`notFrozen`],[`isEmpty`,`empty`],[`isNotEmpty`,`notEmpty`],[`isCallable`,`isFunction`],[`isNotCallable`,`isNotFunction`],[`containsSubset`,`containSubset`]])O[t]=O[e];var am=[];function om(e){let t={use:om,AssertionError:w,util:ec,config:du,expect:em,assert:O,Assertion:E,...tm};return~am.indexOf(e)||(e(t,ec),am.push(e)),t}S(om,`use`);var sm=Symbol.for(`matchers-object`),cm=Symbol.for(`$$jest-matchers-object`),lm=Symbol.for(`expect-global`),um=Symbol.for(`asymmetric-matchers-object`),dm=y.green,fm=y.red,pm=y.inverse,mm=y.bold,hm=y.dim;function gm(e,t=`received`,n=`expected`,r={}){let{comment:i=``,isDirectExpectCall:a=!1,isNot:o=!1,promise:s=``,secondArgument:c=``,expectedColor:l=dm,receivedColor:u=fm,secondArgumentColor:d=dm}=r,f=``,p=`expect`;return!a&&t!==``&&(f+=hm(`${p}(`)+u(t),p=`)`),s!==``&&(f+=hm(`${p}.`)+s,p=``),o&&(f+=`${hm(`${p}.`)}not`,p=``),e.includes(`.`)?p+=e:(f+=hm(`${p}.`)+e,p=``),n===``?p+=`()`:(f+=hm(`${p}(`)+l(n),c&&(f+=hm(`, `)+d(c)),p=`)`),i!==``&&(p+=` // ${i}`),p!==``&&(f+=hm(p)),f}var _m=`·`;function vm(e){return e.replace(/\s+$/gm,e=>_m.repeat(e.length))}function ym(e){return fm(vm(Sr(e)))}function bm(e){return dm(vm(Sr(e)))}function xm(){return{EXPECTED_COLOR:dm,RECEIVED_COLOR:fm,INVERTED_COLOR:pm,BOLD_WEIGHT:mm,DIM_COLOR:hm,diff:po,matcherHint:gm,printReceived:ym,printExpected:bm,printDiffOrStringify:Co,printWithType:Sm}}function Sm(e,t,n){let r=ti(t);return(r!==`null`&&r!==`undefined`?`${e} has type:  ${r}
`:``)+`${e} has value: ${n(t)}`}function Cm(){return globalThis[cm].customEqualityTesters}function k(e,t,n,r){return n||=[],eh(e,t,[],[],n,r?ih:rh)}function wm(e){return!!e&&typeof e==`object`&&`asymmetricMatch`in e&&ah(`Function`,e.asymmetricMatch)}function Tm(e,t,n){let r=wm(e),i=wm(t);if(r&&i)return;let a=n.filter(e=>!(e===bh||yh.has(e)));if(r)return e.asymmetricMatch(t,a);if(i)return t.asymmetricMatch(e,a)}function Em(e){if(typeof Error.isError==`function`)return Error.isError(e);switch(Object.prototype.toString.call(e)){case`[object Error]`:case`[object Exception]`:case`[object DOMException]`:return!0;default:return e instanceof Error}}function eh(e,t,n,r,i,a){let o=!0,s=Tm(e,t,i);if(s!==void 0)return s;let c={equals:k};for(let n=0;n<i.length;n++){let r=i[n].call(c,e,t,i);if(r!==void 0)return r}if(typeof URL==`function`&&e instanceof URL&&t instanceof URL)return e.href===t.href;if(Object.is(e,t))return!0;if(e===null||t===null)return e===t;let l=Object.prototype.toString.call(e);if(l!==Object.prototype.toString.call(t))return!1;switch(l){case`[object Boolean]`:case`[object String]`:case`[object Number]`:return typeof e==typeof t?typeof e!=`object`&&typeof t!=`object`?Object.is(e,t):Object.is(e.valueOf(),t.valueOf()):!1;case`[object Date]`:{let n=+e,r=+t;return n===r||Number.isNaN(n)&&Number.isNaN(r)}case`[object RegExp]`:return e.source===t.source&&e.flags===t.flags;case`[object Temporal.Instant]`:case`[object Temporal.ZonedDateTime]`:case`[object Temporal.PlainDateTime]`:case`[object Temporal.PlainDate]`:case`[object Temporal.PlainTime]`:case`[object Temporal.PlainYearMonth]`:case`[object Temporal.PlainMonthDay]`:return e.equals(t);case`[object Temporal.Duration]`:return e.toString()===t.toString()}if(typeof e!=`object`||typeof t!=`object`)return!1;if(oh(e)&&oh(t))return e.isEqualNode(t);let u=n.length;for(;u--;)if(n[u]===e)return r[u]===t;else if(r[u]===t)return!1;if(n.push(e),r.push(t),l===`[object Array]`&&e.length!==t.length)return!1;if(Em(e)&&Em(t))try{return th(e,t,n,r,i,a)}finally{n.pop(),r.pop()}let d=nh(e,a),f,p=d.length;if(nh(t,a).length!==p)return!1;for(;p--;)if(f=d[p],!(o=a(t,f)&&eh(e[f],t[f],n,r,i,a)))return!1;return n.pop(),r.pop(),o}function th(e,t,n,r,i,a){let o=Object.prototype.toString.call(e)===Object.prototype.toString.call(t)&&e.name===t.name&&e.message===t.message;return t.cause!==void 0&&(o&&=eh(e.cause,t.cause,n,r,i,a)),e instanceof AggregateError&&t instanceof AggregateError&&(o&&=eh(e.errors,t.errors,n,r,i,a)),o&&=eh({...e},{...t},n,r,i,a)}function nh(e,t){let n=[];for(let r in e)t(e,r)&&n.push(r);for(let t of Object.getOwnPropertySymbols(e))Object.getOwnPropertyDescriptor(e,t).enumerable&&n.push(t);return n}function rh(e,t){return ih(e,t)&&e[t]!==void 0}function ih(e,t){return Object.hasOwn(e,t)}function ah(e,t){return Object.prototype.toString.apply(t)===`[object ${e}]`}function oh(e){return typeof e==`object`&&!!e&&`nodeType`in e&&typeof e.nodeType==`number`&&`nodeName`in e&&typeof e.nodeName==`string`&&`isEqualNode`in e&&typeof e.isEqualNode==`function`}var sh=`@@__IMMUTABLE_KEYED__@@`,ch=`@@__IMMUTABLE_SET__@@`,lh=`@@__IMMUTABLE_LIST__@@`,uh=`@@__IMMUTABLE_ORDERED__@@`,dh=`@@__IMMUTABLE_RECORD__@@`;function fh(e){return typeof e==`object`&&!!e&&!Array.isArray(e)}var ph=Symbol.iterator;function mh(e){return!!(e!=null&&e[ph])}function hh(e){return ArrayBuffer.isView(e)}function gh(e){return Object.keys(e).slice(e.length).map(t=>[t,Reflect.get(e,t)])}function _h(e,t,n=[],r=[],i=[]){if(typeof e!=`object`||typeof t!=`object`||Array.isArray(e)||Array.isArray(t)||!mh(e)||!mh(t))return;if(e.constructor!==t.constructor)return!1;let a=r.length;for(;a--;)if(r[a]===e)return i[a]===t;r.push(e),i.push(t);let o=[...n.filter(e=>e!==_h),function(e,t){return _h(e,t,[...n],[...r],[...i])}];if(e.size!==void 0){if(e.size!==t.size)return!1;if(ah(`Set`,e)||function(e){return!!(e&&e[ch]&&!e[uh])}(e)){let n=!0;for(let r of e)if(!t.has(r)){let e=!1;for(let n of t)k(r,n,o)===!0&&(e=!0);if(e===!1){n=!1;break}}return r.pop(),i.pop(),n}if(ah(`Map`,e)||function(e){return!!(e&&e[sh]&&!e[uh])}(e)){let n=!0;for(let r of e)if(!t.has(r[0])||!k(r[1],t.get(r[0]),o)){let e=!1;for(let n of t){let t=k(r[0],n[0],o),i=!1;t===!0&&(i=k(r[1],n[1],o)),i===!0&&(e=!0)}if(e===!1){n=!1;break}}return r.pop(),i.pop(),n}}if(hh(e)&&hh(t)){if(e.length!==t.length)return!1;for(let n=0;n<e.length;n++)if(!Object.is(e[n],t[n])&&!k(e[n],t[n],o))return!1;return k(gh(e),gh(t),o)?(r.pop(),i.pop(),!0):!1}let s=t[ph]();for(let t of e){let e=s.next();if(e.done||!k(t,e.value,o))return!1}return!s.next().done||!(e&&fh(e)&&e[lh])&&!(e&&fh(e)&&e[sh]&&e[uh])&&!(e&&fh(e)&&e[ch]&&e[uh])&&!(e&&fh(e)&&e[dh])&&!k(Object.entries(e),Object.entries(t),o)?!1:(r.pop(),i.pop(),!0)}function vh(e,t){return!e||typeof e!=`object`||e===Object.prototype?!1:Object.hasOwn(e,t)||vh(Object.getPrototypeOf(e),t)}var yh=new WeakSet;function bh(e,t,n=[]){let r=n.filter(e=>e!==bh),i=(e=new WeakMap)=>function(e){return yh.add(e),e}((t,n)=>{if(ei(n)&&!Em(n)&&!Array.isArray(n)&&!(n instanceof Date)&&!(n instanceof Set)&&!(n instanceof Map))return Object.keys(n).every(a=>{if(n[a]!=null&&typeof n[a]==`object`){if(e.has(n[a]))return k(t[a],n[a],r);e.set(n[a],!0)}let o=t!=null&&vh(t,a)&&k(t[a],n[a],[...r,i(e)]);return e.delete(n[a]),o})});return i()(e,t)}function xh(e,t){if(e!=null&&t!=null&&e.constructor!==t.constructor)return!1}function Sh(e,t){let n=e,r=t;if(!(e instanceof DataView&&t instanceof DataView)){if(!(e instanceof ArrayBuffer)||!(t instanceof ArrayBuffer))return;try{n=new DataView(e),r=new DataView(t)}catch{return}}if(n.byteLength!==r.byteLength)return!1;for(let e=0;e<n.byteLength;e++)if(n.getUint8(e)!==r.getUint8(e))return!1;return!0}function Ch(e,t,n=[]){if(!Array.isArray(e)||!Array.isArray(t))return;let r=Object.keys(e),i=Object.keys(t);return k(e,t,n.filter(e=>e!==Ch),!0)&&k(r,i)}function wh(e,t=`#{this}`,n=`#{exp}`){let r=`expected ${t} to be ${n} // Object.is equality`;return[`toStrictEqual`,`toEqual`].includes(e)?`${r}

If it should pass with deep equality, replace "toBe" with "${e}"

Expected: ${t}
Received: serializes to the same string
`:r}function Th(e,t){return`${t} ${e}${t===1?``:`s`}`}function Eh(e){return[...Object.keys(e),...Object.getOwnPropertySymbols(e).filter(t=>Object.getOwnPropertyDescriptor(e,t)?.enumerable)]}function eg(e,t,n){let r=0,i=(e=new WeakMap)=>(t,a)=>{if(Array.isArray(t)){if(Array.isArray(a)&&a.length===t.length)return a.map((n,r)=>i(e)(t[r],n))}else if(t instanceof Date)return t;else if(ei(t)&&ei(a)){if(k(t,a,[...n,_h,bh]))return a;let o={};e.set(t,o),typeof t.constructor==`function`&&typeof t.constructor.name==`string`&&Object.defineProperty(o,"constructor",{enumerable:!1,value:t.constructor});for(let n of Eh(t))vh(a,n)?o[n]=e.has(t[n])?e.get(t[n]):i(e)(t[n],a[n]):e.has(t[n])||(r+=1,ei(t[n])&&(r+=Eh(t[n]).length),i(e)(t[n],a[n]));if(Eh(o).length>0)return o}return t};return{subset:i()(e,t),stripped:r}}function tg(e){return!!e&&(typeof e==`object`||typeof e==`function`)&&e[`~standard`]&&typeof e[`~standard`].validate==`function`}if(!Object.hasOwn(globalThis,sm)){let e=new WeakMap,t=Object.create(null),n=[],r=Object.create(null);Object.defineProperty(globalThis,sm,{configurable:!0,get:()=>e}),Object.defineProperty(globalThis,cm,{configurable:!0,get:()=>({state:e.get(globalThis[lm]),matchers:t,customEqualityTesters:n})}),Object.defineProperty(globalThis,um,{configurable:!0,get:()=>r})}function ng(e){return globalThis[sm].get(e)}var rg=class{sample;inverse;$$typeof=Symbol.for(`jest.asymmetricMatcher`);constructor(e,t=!1){this.sample=e,this.inverse=t}getMatcherContext(e){return{...ng(e||globalThis[lm]),equals:k,isNot:this.inverse,customTesters:Cm(),utils:{...xm(),diff:po,stringify:Sr,iterableEquality:_h,subsetEquality:bh}}}};rg.prototype[Symbol.for(`chai/inspect`)]=function(e){let t=Sr(this,e.depth,{min:!0});return t.length<=e.truncate?t:`${this.toString()}{…}`};var ig=class extends rg{constructor(e,t=!1){if(!ah(`String`,e))throw Error(`Expected is not a string`);super(e,t)}asymmetricMatch(e){let t=ah(`String`,e)&&e.includes(this.sample);return this.inverse?!t:t}toString(){return`String${this.inverse?`Not`:``}Containing`}getExpectedType(){return`string`}},ag=class extends rg{asymmetricMatch(e){return e!=null}toString(){return`Anything`}toAsymmetricMatcher(){return`Anything`}},og=class extends rg{constructor(e,t=!1){super(e,t)}getPrototype(e){return Object.getPrototypeOf?Object.getPrototypeOf(e):e.constructor.prototype===e?null:e.constructor.prototype}hasProperty(e,t){return e?Object.hasOwn(e,t)?!0:this.hasProperty(this.getPrototype(e),t):!1}getProperties(e){return[...Object.keys(e),...Object.getOwnPropertySymbols(e).filter(t=>Object.getOwnPropertyDescriptor(e,t)?.enumerable)]}asymmetricMatch(e,t){if(typeof this.sample!=`object`)throw TypeError(`You must provide an object to ${this.toString()}, not '${typeof this.sample}'.`);let n=!0,r=this.getProperties(this.sample);for(let i of r)if(!this.hasProperty(e,i)||!k(this.sample[i],e[i],t)){n=!1;break}return this.inverse?!n:n}toString(){return`Object${this.inverse?`Not`:``}Containing`}getExpectedType(){return`object`}},sg=class extends rg{constructor(e,t=!1){super(e,t)}asymmetricMatch(e,t){if(!Array.isArray(this.sample))throw TypeError(`You must provide an array to ${this.toString()}, not '${typeof this.sample}'.`);let n=this.sample.length===0||Array.isArray(e)&&this.sample.every(n=>e.some(e=>k(n,e,t)));return this.inverse?!n:n}toString(){return`Array${this.inverse?`Not`:``}Containing`}getExpectedType(){return`array`}},cg=class extends rg{constructor(e){if(e===void 0)throw TypeError(`any() expects to be passed a constructor function. Please pass one or use anything() to match any object.`);super(e)}fnNameFor(e){if(e.name)return e.name;let t=Function.prototype.toString.call(e).match(/^(?:async)?\s*function\s*(?:\*\s*)?([\w$]+)\s*\(/);return t?t[1]:`<anonymous>`}asymmetricMatch(e){return this.sample===String?typeof e==`string`||e instanceof String:this.sample===Number?typeof e==`number`||e instanceof Number:this.sample===Function?typeof e==`function`||typeof e==`function`:this.sample===Boolean?typeof e==`boolean`||e instanceof Boolean:this.sample===BigInt?typeof e==`bigint`||e instanceof BigInt:this.sample===Symbol?typeof e==`symbol`||e instanceof Symbol:this.sample===Object?typeof e==`object`:e instanceof this.sample}toString(){return`Any`}getExpectedType(){return this.sample===String?`string`:this.sample===Number?`number`:this.sample===Function?`function`:this.sample===Object?`object`:this.sample===Boolean?`boolean`:this.fnNameFor(this.sample)}toAsymmetricMatcher(){return`Any<${this.fnNameFor(this.sample)}>`}},lg=class extends rg{constructor(e,t=!1){if(!ah(`String`,e)&&!ah(`RegExp`,e))throw Error(`Expected is not a String or a RegExp`);super(new RegExp(e),t)}asymmetricMatch(e){let t=ah(`String`,e)&&this.sample.test(e);return this.inverse?!t:t}toString(){return`String${this.inverse?`Not`:``}Matching`}getExpectedType(){return`string`}},ug=class extends rg{precision;constructor(e,t=2,n=!1){if(!ah(`Number`,e))throw Error(`Expected is not a Number`);if(!ah(`Number`,t))throw Error(`Precision is not a Number`);super(e),this.inverse=n,this.precision=t}asymmetricMatch(e){if(!ah(`Number`,e))return!1;let t=!1;return t=e===1/0&&this.sample===1/0||e===-1/0&&this.sample===-1/0||Math.abs(this.sample-e)<10**-this.precision/2,this.inverse?!t:t}toString(){return`Number${this.inverse?`Not`:``}CloseTo`}getExpectedType(){return`number`}toAsymmetricMatcher(){return[this.toString(),this.sample,`(${Th(`digit`,this.precision)})`].join(` `)}},dg=class extends rg{result;constructor(e,t=!1){if(!tg(e))throw TypeError(`SchemaMatching expected to receive a Standard Schema.`);super(e,t)}asymmetricMatch(e){let t=this.sample[`~standard`].validate(e);if(t instanceof Promise)throw TypeError(`Async schema validation is not supported in asymmetric matchers.`);this.result=t;let n=!this.result.issues||this.result.issues.length===0;return this.inverse?!n:n}toString(){return`Schema${this.inverse?`Not`:``}Matching`}getExpectedType(){return`object`}toAsymmetricMatcher(){let{utils:e}=this.getMatcherContext();return(this.result?.issues||[]).length>0?`${this.toString()} ${e.stringify(this.result,void 0,{printBasicPrototype:!1})}`:this.toString()}},fg=(e,t)=>{t.addMethod(e.expect,`anything`,()=>new ag),t.addMethod(e.expect,`any`,e=>new cg(e)),t.addMethod(e.expect,`stringContaining`,e=>new ig(e)),t.addMethod(e.expect,`objectContaining`,e=>new og(e)),t.addMethod(e.expect,`arrayContaining`,e=>new sg(e)),t.addMethod(e.expect,`stringMatching`,e=>new lg(e)),t.addMethod(e.expect,`closeTo`,(e,t)=>new ug(e,t)),t.addMethod(e.expect,`schemaMatching`,e=>new dg(e)),e.expect.not={stringContaining:e=>new ig(e,!0),objectContaining:e=>new og(e,!0),arrayContaining:e=>new sg(e,!0),stringMatching:e=>new lg(e,!0),closeTo:(e,t)=>new ug(e,t,!0),schemaMatching:e=>new dg(e,!0)}};function pg(e,t,n){let r=e.flag(t,`soft`)?`.soft`:``,i=e.flag(t,`negate`)?`not.`:``,a=`${e.flag(t,`_name`)}(${n?`expected`:``})`,o=e.flag(t,`promise`);return`expect${r}(actual)${o?`.${o}`:``}.${i}${a}`}function mg(e,t,n,r,i){let a=e;if(a&&t instanceof Promise){t=t.finally(()=>{if(!a.promises)return;let e=a.promises.indexOf(t);e!==-1&&a.promises.splice(e,1)}),a.promises||=[],i&&(t=t.then(oi,e=>{hg(a,e)})),a.promises.push(t);let e=!1;return a.onFinished??=[],a.onFinished.push(()=>{if(!e){let e=Error(`Promise returned by \`${n}\` was not awaited. This assertion is asynchronous and must be awaited; otherwise, it is not guaranteed to complete before the test finishes:

await ${n}
`);throw r.stack&&(e.stack=r.stack.replace(r.message,e.message)),e}}),{then(n,r){return e=!0,t.then(n,r)},catch(n){return e=!0,t.catch(n)},finally(n){return e=!0,t.finally(n)},[Symbol.toStringTag]:`Promise`}}return t}function hg(e,t){e.result||={state:`fail`},e.result.state=`fail`,e.result.errors||=[],e.result.errors.push(xs(t))}function gg(e,t,n){return function(...r){if(t!==`withTest`&&e.flag(this,`_name`,t),!e.flag(this,`soft`)||e.flag(this,`promise`))try{return n.apply(this,r)}finally{}let i=e.flag(this,`vitest-test`);if(!i)throw Error(`expect.soft() can only be used inside a test`);try{let e=n.apply(this,r);return e&&typeof e==`object`&&typeof e.then==`function`?e.then(oi,e=>{hg(i,e)}):e}catch(e){hg(i,e)}}}var _g=(e,t)=>{let{AssertionError:n}=e,r=Cm();function i(n,r){let i=n=>{let i=gg(t,n,r);t.addMethod(e.Assertion.prototype,n,i),t.addMethod(globalThis[cm].matchers,n,i)};Array.isArray(n)?n.forEach(e=>i(e)):i(n)}[`throw`,`throws`,`Throw`].forEach(r=>{t.overwriteMethod(e.Assertion.prototype,r,e=>function(...r){let i=t.flag(this,`promise`),a=t.flag(this,`object`),o=t.flag(this,`negate`);if(i===`rejects`)t.flag(this,`object`,()=>{throw a});else if(i===`resolves`&&typeof a!=`function`){if(o)return;{let e=t.flag(this,`message`)||`expected promise to throw an error, but it didn't`;throw new n(e,{showDiff:!1},t.flag(this,`ssfi`))}}e.apply(this,r)})}),i(`withTest`,function(e){return t.flag(this,`vitest-test`,e),this}),i(`toEqual`,function(e){let n=t.flag(this,`object`),i=k(n,e,[...r,_h]);return this.assert(i,`expected #{this} to deeply equal #{exp}`,`expected #{this} to not deeply equal #{exp}`,e,n)}),i(`toStrictEqual`,function(e){let n=t.flag(this,`object`),i=k(n,e,[...r,_h,xh,Ch,Sh],!0);return this.assert(i,`expected #{this} to strictly equal #{exp}`,`expected #{this} to not strictly equal #{exp}`,e,n)}),i(`toBe`,function(e){let t=this._obj,n=Object.is(t,e),i=``;return n||(k(t,e,[...r,_h,xh,Ch,Sh],!0)?i=`toStrictEqual`:k(t,e,[...r,_h])&&(i=`toEqual`)),this.assert(n,wh(i),`expected #{this} not to be #{exp} // Object.is equality`,e,t)}),i(`toMatchObject`,function(e){let i=this._obj,a=k(i,e,[...r,_h,bh]),o=t.flag(this,`negate`),{subset:s,stripped:c}=eg(i,e,r);if(a&&o||!a&&!o){let r=t.getMessage(this,[a,`expected #{this} to match object #{exp}`,`expected #{this} to not match object #{exp}`,e,s,!1]),i=c===0?r:`${r}
(${c} matching ${c===1?`property`:`properties`} omitted from actual)`;throw new n(i,{showDiff:!0,expected:e,actual:s})}}),i(`toMatch`,function(e){let t=this._obj;if(typeof t!=`string`)throw TypeError(`.toMatch() expects to receive a string, but got ${typeof t}`);return this.assert(typeof e==`string`?t.includes(e):t.match(e),`expected #{this} to match #{exp}`,`expected #{this} not to match #{exp}`,e,t)}),i(`toContain`,function(e){let n=this._obj;if(typeof Node<`u`&&n instanceof Node){if(!(e instanceof Node))throw TypeError(`toContain() expected a DOM node as the argument, but got ${typeof e}`);return this.assert(n.contains(e),`expected #{this} to contain element #{exp}`,`expected #{this} not to contain element #{exp}`,e,n)}if(typeof DOMTokenList<`u`&&n instanceof DOMTokenList){Er(e,`class name`,[`string`]);let r=t.flag(this,`negate`)?n.value.replace(e,``).trim():`${n.value} ${e}`;return this.assert(n.contains(e),`expected "${n.value}" to contain "${e}"`,`expected "${n.value}" not to contain "${e}"`,r,n.value)}return typeof n==`string`&&typeof e==`string`?this.assert(n.includes(e),`expected #{this} to contain #{exp}`,`expected #{this} not to contain #{exp}`,e,n):(n!=null&&typeof n!=`string`&&t.flag(this,`object`,Array.from(n)),this.contain(e))}),i(`toContainEqual`,function(e){let n=t.flag(this,`object`),i=Array.from(n).findIndex(t=>k(t,e,[...r,_h]));this.assert(i!==-1,`expected #{this} to deep equally contain #{exp}`,`expected #{this} to not deep equally contain #{exp}`,e)}),i(`toBeTruthy`,function(){let e=t.flag(this,`object`);this.assert(!!e,`expected #{this} to be truthy`,`expected #{this} to not be truthy`,!0,e)}),i(`toBeFalsy`,function(){let e=t.flag(this,`object`);this.assert(!e,`expected #{this} to be falsy`,`expected #{this} to not be falsy`,!1,e)}),i(`toBeGreaterThan`,function(e){let t=this._obj;return Er(t,`actual`,[`number`,`bigint`]),Er(e,`expected`,[`number`,`bigint`]),this.assert(t>e,`expected ${t} to be greater than ${e}`,`expected ${t} to be not greater than ${e}`,e,t,!1)}),i(`toBeGreaterThanOrEqual`,function(e){let t=this._obj;return Er(t,`actual`,[`number`,`bigint`]),Er(e,`expected`,[`number`,`bigint`]),this.assert(t>=e,`expected ${t} to be greater than or equal to ${e}`,`expected ${t} to be not greater than or equal to ${e}`,e,t,!1)}),i(`toBeLessThan`,function(e){let t=this._obj;return Er(t,`actual`,[`number`,`bigint`]),Er(e,`expected`,[`number`,`bigint`]),this.assert(t<e,`expected ${t} to be less than ${e}`,`expected ${t} to be not less than ${e}`,e,t,!1)}),i(`toBeLessThanOrEqual`,function(e){let t=this._obj;return Er(t,`actual`,[`number`,`bigint`]),Er(e,`expected`,[`number`,`bigint`]),this.assert(t<=e,`expected ${t} to be less than or equal to ${e}`,`expected ${t} to be not less than or equal to ${e}`,e,t,!1)}),i(`toBeNaN`,function(){let e=t.flag(this,`object`);this.assert(Number.isNaN(e),`expected #{this} to be NaN`,`expected #{this} not to be NaN`,NaN,e)}),i(`toBeUndefined`,function(){let e=t.flag(this,`object`);this.assert(e===void 0,`expected #{this} to be undefined`,`expected #{this} not to be undefined`,void 0,e)}),i(`toBeNull`,function(){let e=t.flag(this,`object`);this.assert(e===null,`expected #{this} to be null`,`expected #{this} not to be null`,null,e)}),i(`toBeNullable`,function(){let e=t.flag(this,`object`);this.assert(e==null,`expected #{this} to be nullish`,`expected #{this} not to be nullish`,null,e)}),i(`toBeDefined`,function(){let e=t.flag(this,`object`);this.assert(e!==void 0,`expected #{this} to be defined`,`expected #{this} to be undefined`,e)}),i(`toBeTypeOf`,function(e){let t=typeof this._obj,n=e===t;return this.assert(n,`expected #{this} to be type of #{exp}`,`expected #{this} not to be type of #{exp}`,e,t)}),i(`toBeInstanceOf`,function(e){return this.instanceOf(e)}),i(`toHaveLength`,function(e){return this.have.length(e)}),i(`toHaveProperty`,function(...e){Array.isArray(e[0])&&(e[0]=e[0].map(e=>String(e).replace(/([.[\]])/g,`\\$1`)).join(`.`));let n=this._obj;if(n==null)throw TypeError(`.toHaveProperty() expects to receive a valid object, but got ${n}`);let[i,a]=e,{value:o,exists:s}=Object.hasOwn(n,i)?{value:n[i],exists:!0}:t.getPathInfo(n,i),c=s&&(e.length===1||k(a,o,[...r,_h])),l=e.length===1?``:` with value ${wr(a,{truncate:40})}`;return this.assert(c,`expected #{this} to have property "${i}"${l}`,`expected #{this} to not have property "${i}"${l}`,a,s?o:void 0)}),i(`toBeCloseTo`,function(e,t=2){let n=this._obj,r=!1,i=0,a=0;return e===1/0&&n===1/0||e===-1/0&&n===-1/0?r=!0:(i=10**-t/2,a=Math.abs(n-e),r=a<i),this.assert(r,`expected #{this} to be close to #{exp}, received difference is ${a}, but expected ${i}`,`expected #{this} to not be close to #{exp}, received difference is ${a}, but expected ${i}`,e,n,!1)});function a(e){return function(e){if(!ds(e._obj))throw TypeError(`${t.inspect(e._obj)} is not a spy or a call to a spy!`)}(e),e._obj}i([`toHaveBeenCalledTimes`,`toBeCalledTimes`],function(e){let t=a(this),n=t.getMockName(),r=t.mock.calls.length;return this.assert(r===e,`expected "${n}" to be called #{exp} times, but got ${r} times`,`expected "${n}" to not be called #{exp} times`,e,r,!1)}),i(`toHaveBeenCalledOnce`,function(){let e=a(this),t=e.getMockName(),n=e.mock.calls.length;return this.assert(n===1,`expected "${t}" to be called once, but got ${n} times`,`expected "${t}" to not be called once`,1,n,!1)}),i([`toHaveBeenCalled`,`toBeCalled`],function(){let e=a(this),r=e.getMockName(),i=e.mock.calls.length,o=i>0,s=t.flag(this,`negate`),c=t.getMessage(this,[o,`expected "${r}" to be called at least once`,`expected "${r}" to not be called at all, but actually been called ${i} times`,!0,o]);if(o&&s&&(c=yg(e,c)),o&&s||!o&&!s)throw new n(c)});function o(e,t){return e.length===t.length&&e.every((e,n)=>k(e,t[n],[...r,_h]))}i([`toHaveBeenCalledWith`,`toBeCalledWith`],function(...e){let r=a(this),i=r.getMockName(),s=r.mock.calls.some(t=>o(t,e)),c=t.flag(this,`negate`);if(s&&c||!s&&!c){let a=t.getMessage(this,[s,`expected "${i}" to be called with arguments: #{exp}`,`expected "${i}" to not be called with arguments: #{exp}`,e]);throw new n(yg(r,a,e))}}),i(`toHaveBeenCalledExactlyOnceWith`,function(...e){let r=a(this),i=r.getMockName(),s=r.mock.calls.length,c=r.mock.calls.some(t=>o(t,e))&&s===1,l=t.flag(this,`negate`);if(c&&l||!c&&!l){let a=t.getMessage(this,[c,`expected "${i}" to be called once with arguments: #{exp}`,`expected "${i}" to not be called once with arguments: #{exp}`,e]);throw new n(yg(r,a,e))}}),i(`toHaveBeenNthCalledWith`,function(e,...t){let n=a(this),r=n.getMockName(),i=n.mock.calls[e-1],s=n.mock.calls.length,c=e<=s;this.assert(i&&o(i,t),`expected ${si(e)} "${r}" call to have been called with #{exp}${c?``:`, but called only ${s} times`}`,`expected ${si(e)} "${r}" call to not have been called with #{exp}`,t,i,c)}),i(`toHaveBeenLastCalledWith`,function(...e){let t=a(this),n=t.getMockName(),r=t.mock.calls.at(-1);this.assert(r&&o(r,e),`expected last "${n}" call to have been called with #{exp}`,`expected last "${n}" call to not have been called with #{exp}`,e,r)});function s(e,t,n){let r=e.mock.invocationCallOrder,i=t.mock.invocationCallOrder;return r.length===0?!n:i.length!==0&&r[0]<i[0]}i([`toHaveBeenCalledBefore`],function(e,n=!0){let r=a(this);if(!ds(e))throw TypeError(`${t.inspect(e)} is not a spy or a call to a spy`);this.assert(s(r,e,n),`expected "${r.getMockName()}" to have been called before "${e.getMockName()}"`,`expected "${r.getMockName()}" to not have been called before "${e.getMockName()}"`,e,r)}),i([`toHaveBeenCalledAfter`],function(e,n=!0){let r=a(this);if(!ds(e))throw TypeError(`${t.inspect(e)} is not a spy or a call to a spy`);this.assert(s(e,r,n),`expected "${r.getMockName()}" to have been called after "${e.getMockName()}"`,`expected "${r.getMockName()}" to not have been called after "${e.getMockName()}"`,e,r)}),i([`toThrow`,`toThrowError`],function(e){if(typeof e==`string`||e===void 0||e instanceof RegExp)return this.throws(e);let i=this._obj,a=t.flag(this,`promise`),o=t.flag(this,`negate`),s=null;if(a===`rejects`)s=i;else if(a===`resolves`&&typeof i!=`function`){if(o)return;{let e=t.flag(this,`message`)||`expected promise to throw an error, but it didn't`;throw new n(e,{showDiff:!1},t.flag(this,`ssfi`))}}else{let e=!1;try{i()}catch(t){e=!0,s=t}if(!e&&!o){let e=t.flag(this,`message`)||`expected function to throw an error, but it didn't`;throw new n(e,{showDiff:!1},t.flag(this,`ssfi`))}}if(typeof e==`function`){let t=e.name||e.prototype.constructor.name;return this.assert(s&&s instanceof e,`expected error to be instance of ${t}`,`expected error not to be instance of ${t}`,e,s)}if(Em(e)){let t=k(s,e,[...r,_h]);return this.assert(t,`expected a thrown error to be #{exp}`,`expected a thrown error not to be #{exp}`,e,s)}if(typeof e==`object`&&`asymmetricMatch`in e&&typeof e.asymmetricMatch==`function`){let t=e;return this.assert(s&&t.asymmetricMatch(s,[...r,_h]),`expected error to match asymmetric matcher`,`expected error not to match asymmetric matcher`,t,s)}let c=k(s,e,[...r,_h]);return this.assert(c,`expected a thrown value to equal #{exp}`,`expected a thrown value not to equal #{exp}`,e,s)}),[{name:`toHaveResolved`,condition:e=>e.mock.settledResults.length>0&&e.mock.settledResults.some(({type:e})=>e===`fulfilled`),action:`resolved`},{name:[`toHaveReturned`,`toReturn`],condition:e=>e.mock.calls.length>0&&e.mock.results.some(({type:e})=>e!==`throw`),action:`called`}].forEach(({name:e,condition:t,action:n})=>{i(e,function(){let e=a(this),r=e.getMockName(),i=t(e);this.assert(i,`expected "${r}" to be successfully ${n} at least once`,`expected "${r}" to not be successfully ${n}`,i,!i,!1)})}),[{name:`toHaveResolvedTimes`,condition:(e,t)=>e.mock.settledResults.reduce((e,{type:t})=>t===`fulfilled`?++e:e,0)===t,action:`resolved`},{name:[`toHaveReturnedTimes`,`toReturnTimes`],condition:(e,t)=>e.mock.results.reduce((e,{type:t})=>t===`throw`?e:++e,0)===t,action:`called`}].forEach(({name:e,condition:t,action:n})=>{i(e,function(e){let r=a(this),i=r.getMockName(),o=t(r,e);this.assert(o,`expected "${i}" to be successfully ${n} ${e} times`,`expected "${i}" to not be successfully ${n} ${e} times`,`expected resolved times: ${e}`,`received resolved times: ${o}`,!1)})}),[{name:`toHaveResolvedWith`,condition:(e,t)=>e.mock.settledResults.some(({type:e,value:n})=>e===`fulfilled`&&k(t,n,[...r,_h])),action:`resolve`},{name:[`toHaveReturnedWith`,`toReturnWith`],condition:(e,t)=>e.mock.results.some(({type:e,value:n})=>e===`return`&&k(t,n,[...r,_h])),action:`return`}].forEach(({name:e,condition:r,action:o})=>{i(e,function(e){let i=a(this),s=r(i,e),c=t.flag(this,`negate`);if(s&&c||!s&&!c){let r=i.getMockName(),a=t.getMessage(this,[s,`expected "${r}" to ${o} with: #{exp} at least once`,`expected "${r}" to not ${o} with: #{exp}`,e]),c=o===`return`?i.mock.results:i.mock.settledResults;throw new n(function(e,t,n,r){return t.length&&(n+=y.gray(`

Received:

${t.map((t,n)=>{let i=y.bold(`  ${si(n+1)} ${e.getMockName()} call return:

`);return i+=r?vg(r,t.value):Sr(t).split(`
`).map(e=>`    ${e}`).join(`
`),i+=`
`}).join(`
`)}`)),n+=y.gray(`

Number of calls: ${y.bold(e.mock.calls.length)}
`)}(i,c,a,e))}})}),[{name:`toHaveLastResolvedWith`,condition:(e,t)=>{let n=e.mock.settledResults.at(-1);return!!(n&&n.type===`fulfilled`&&k(n.value,t,[...r,_h]))},action:`resolve`},{name:`toHaveLastReturnedWith`,condition:(e,t)=>{let n=e.mock.results.at(-1);return!!(n&&n.type===`return`&&k(n.value,t,[...r,_h]))},action:`return`}].forEach(({name:e,condition:t,action:n})=>{i(e,function(e){let r=a(this),i=(n===`return`?r.mock.results:r.mock.settledResults).at(-1),o=r.getMockName();this.assert(t(r,e),`expected last "${o}" call to ${n} #{exp}`,`expected last "${o}" call to not ${n} #{exp}`,e,i?.value)})}),[{name:`toHaveNthResolvedWith`,condition:(e,t,n)=>{let i=e.mock.settledResults[t-1];return i&&i.type===`fulfilled`&&k(i.value,n,[...r,_h])},action:`resolve`},{name:`toHaveNthReturnedWith`,condition:(e,t,n)=>{let i=e.mock.results[t-1];return i&&i.type===`return`&&k(i.value,n,[...r,_h])},action:`return`}].forEach(({name:e,condition:t,action:n})=>{i(e,function(e,r){let i=a(this),o=i.getMockName(),s=(n===`return`?i.mock.results:i.mock.settledResults)[e-1],c=`${si(e)} call`;this.assert(t(i,e,r),`expected ${c} "${o}" call to ${n} #{exp}`,`expected ${c} "${o}" call to not ${n} #{exp}`,r,s?.value)})}),i(`withContext`,function(e){for(let n in e)t.flag(this,n,e[n]);return this}),t.addProperty(e.Assertion.prototype,`resolves`,function(){let r=Error(`resolves`);t.flag(this,`promise`,`resolves`),t.flag(this,`error`,r);let i=t.flag(this,`vitest-test`),a=t.flag(this,`object`);if(t.flag(this,`poll`))throw SyntaxError(`expect.poll() is not supported in combination with .resolves`);if(typeof a?.then!=`function`)throw TypeError(`You must provide a Promise to expect() when using .resolves, not '${typeof a}'.`);let o=new Proxy(this,{get:(s,c,l)=>{let u=Reflect.get(s,c,l);return typeof u==`function`?(...e)=>{t.flag(this,`_name`,c);let o=Promise.resolve(a).then(n=>(t.flag(this,`object`,n),u.call(this,...e)),e=>{let r=new n(`promise rejected "${t.inspect(e)}" instead of resolving`,{showDiff:!1});throw r.cause=e,r}).catch(e=>{throw Em(e)&&r.stack&&(e.stack=r.stack.replace(r.message,e.message)),e});return mg(i,o,pg(t,this,!!e.length),r,t.flag(this,`soft`))}:u instanceof e.Assertion?o:u}});return o}),t.addProperty(e.Assertion.prototype,`rejects`,function(){let r=Error(`rejects`);t.flag(this,`promise`,`rejects`),t.flag(this,`error`,r);let i=t.flag(this,`vitest-test`),a=t.flag(this,`object`),o=typeof a==`function`?a():a;if(t.flag(this,`poll`))throw SyntaxError(`expect.poll() is not supported in combination with .rejects`);if(typeof o?.then!=`function`)throw TypeError(`You must provide a Promise to expect() when using .rejects, not '${typeof o}'.`);let s=new Proxy(this,{get:(a,c,l)=>{let u=Reflect.get(a,c,l);return typeof u==`function`?(...e)=>{t.flag(this,`_name`,c);let a=Promise.resolve(o).then(e=>{throw new n(`promise resolved "${t.inspect(e)}" instead of rejecting`,{showDiff:!0,expected:Error(`rejected promise`),actual:e})},n=>(t.flag(this,`object`,n),u.call(this,...e))).catch(e=>{throw Em(e)&&r.stack&&(e.stack=r.stack.replace(r.message,e.message)),e});return mg(i,a,pg(t,this,!!e.length),r,t.flag(this,`soft`))}:u instanceof e.Assertion?s:u}});return s})};function vg(e,t){let{replacedExpected:n,replacedActual:r}=wo(ii(t,{forceWritable:!0}),ii(e,{forceWritable:!0}));return po(n,r,{omitAnnotationLines:!0})}function yg(e,t,n){return e.mock.calls.length&&(t+=y.gray(`

Received:

${e.mock.calls.map((t,r)=>{let i=y.bold(`  ${si(r+1)} ${e.getMockName()} call:

`);return i+=n?vg(n,t):Sr(t).split(`
`).map(e=>`    ${e}`).join(`
`),i+=`
`}).join(`
`)}`)),t+=y.gray(`

Number of calls: ${y.bold(e.mock.calls.length)}
`)}var bg=Object.defineProperty,xg=(e,t,n)=>t in e?bg(e,t,{enumerable:!0,configurable:!0,writable:!0,value:n}):e[t]=n,A=(e,t,n)=>xg(e,typeof t==`symbol`?t:t+``,n),Sg,Cg,wg,Tg,Eg;function e_(e){return e.method!==void 0}var t_;{let e=t_||={};e.create=function(e){return e}}var n_;(function(e){e.parseError=-32700,e.invalidRequest=-32600,e.methodNotFound=-32601,e.invalidParams=-32602,e.internalError=-32603;function t(e){return-32099<=e&&e<=-32e3}e.isServerError=t,e.serverError=function(e){if(!t(e))throw Error(`Invalid range for a server error.`);return e},e.unexpectedServerError=-32e3,e.isApplicationError=function(e){return!0},e.applicationError=function(e){return e},e.genericApplicationError=-320100})(n_||={});var r_=class{constructor(){A(this,`listeners`,new Set),A(this,`event`,e=>(this.listeners.add(e),{dispose:()=>{this.listeners.delete(e)}}))}fire(e){this.listeners.forEach(t=>t(e))}},i_=class{constructor(e){A(this,`_value`),A(this,`eventEmitter`),this._value=e,this.eventEmitter=new r_}get value(){return this._value}set value(e){this._value!==e&&(this._value=e,this.eventEmitter.fire(e))}get onChange(){return this.eventEmitter.event}};function a_(e,t){let n=setTimeout(t,e);return{dispose:()=>clearTimeout(n)}}function o_(e,t,n){return e instanceof Set?(e.add(t),{dispose:()=>e.delete(t)}):(e.set(t,n),{dispose:()=>e.delete(t)})}var s_=class{constructor(){A(this,`_state`,`none`),A(this,`promise`),A(this,`resolve`,()=>{}),A(this,`reject`,()=>{}),this.promise=new Promise((e,t)=>{this.resolve=e,this.reject=t})}get state(){return this._state}};Sg=class{constructor(){A(this,`_unprocessedMessages`,[]),A(this,`_messageListener`),A(this,`id`,Sg.id++),A(this,`_state`,new i_({state:`open`})),A(this,`state`,this._state)}setListener(e){if(this._messageListener=e,e)for(;this._unprocessedMessages.length>0&&this._messageListener!==void 0;){let e=this._unprocessedMessages.shift();this._messageListener(e)}}send(e){return this._sendImpl(e)}_dispatchReceivedMessage(e){this._unprocessedMessages.length===0&&this._messageListener?this._messageListener(e):this._unprocessedMessages.push(e)}_onConnectionClosed(){this._state.value={state:`closed`,error:void 0}}log(e){return new c_(this,e??new l_)}},A(Sg,`id`,0);var c_=class{constructor(e,t){A(this,`baseStream`),A(this,`logger`),this.baseStream=e,this.logger=t}get state(){return this.baseStream.state}setListener(e){e===void 0?this.baseStream.setListener(void 0):this.baseStream.setListener(t=>{this.logger.log(this.baseStream,`incoming`,t),e(t)})}send(e){return this.logger.log(this.baseStream,`outgoing`,e),this.baseStream.send(e)}toString(){return`StreamLogger/${this.baseStream.toString()}`}},l_=class{log(e,t,n){console.log(`${t===`incoming`?`<-`:`->`} [${e.toString()}] ${JSON.stringify(n)}`)}},u_=class e{constructor(e){A(this,`connect`),this.connect=e}mapContext(t){return new e(e=>this.connect(e?d_(e,t):void 0))}};function d_(e,t){return{handleNotification:(n,r)=>e.handleNotification(n,t(r)),handleRequest:(n,r,i)=>e.handleRequest(n,r,t(i))}}var f_=class e{constructor(e,t,n){A(this,`_stream`),A(this,`_listener`),A(this,`_logger`),A(this,`_unprocessedResponses`,new Map),A(this,`_lastUsedRequestId`,0),this._stream=e,this._listener=t,this._logger=n,this._stream.setListener(e=>{e_(e)?e.id===void 0?this._processNotification(e):this._processRequest(e):this._processResponse(e)})}static createChannel(t,n){let r=!1;return new u_(i=>{if(r)throw Error(`A channel to the stream ${t} was already constructed!`);return r=!0,new e(t,i,n)})}get state(){return this._stream.state}async _processNotification(e){if(e.id!==void 0)throw Error();if(!this._listener)this._logger&&this._logger.debug({text:`Notification ignored`,message:e});else try{await this._listener.handleNotification({method:e.method,params:e.params||null})}catch(t){this._logger&&this._logger.warn({text:`Exception was thrown while handling notification: ${t}`,exception:t,message:e})}}async _processRequest(e){if(e.id===void 0)throw Error();let t,n;if(this._listener)try{t=await this._listener.handleRequest({method:e.method,params:e.params||null},e.id)}catch(n){this._logger&&this._logger.warn({text:`Exception was thrown while handling request: ${n}`,message:e,exception:n}),t={error:{code:n_.internalError,message:`An unexpected exception was thrown.`,data:void 0}}}else this._logger&&this._logger.debug({text:`Received request even though not listening for requests`,message:e}),t={error:{code:n_.methodNotFound,message:`This endpoint does not listen for requests or notifications.`,data:void 0}};n=`result`in t?{jsonrpc:`2.0`,id:e.id,result:t.result}:{jsonrpc:`2.0`,id:e.id,error:t.error},await this._stream.send(n)}_processResponse(e){let t=``+e.id,n=this._unprocessedResponses.get(t);n?(this._unprocessedResponses.delete(t),n(e)):this._logger&&this._logger.debug({text:`Got an unexpected response message`,message:e})}_newRequestId(){return this._lastUsedRequestId++}sendRequest(e,t,n){let r={jsonrpc:`2.0`,id:this._newRequestId(),method:e.method,params:e.params||void 0};return n&&n(r.id),new Promise((e,t)=>{let n=``+r.id;this._unprocessedResponses.set(n,n=>{`result`in n?e({result:n.result}):(n.error||t(Error(`Response had neither 'result' nor 'error' field set.`)),e({error:n.error}))}),this._stream.send(r).then(void 0,e=>{this._unprocessedResponses.delete(n),t(e)})})}sendNotification(e,t){let n={jsonrpc:`2.0`,id:void 0,method:e.method,params:e.params||void 0};return this._stream.send(n)}toString(){return`StreamChannel/`+this._stream.toString()}},p_;{let e=p_||={};e.sAny=function(){return{deserializeFromJson:e=>({hasErrors:!1,value:e}),serializeToJson:e=>e}},e.sEmptyObject=function(){return{deserializeFromJson:e=>({hasErrors:!1,value:{}}),serializeToJson:e=>({})}},e.sVoidFromNull=function(){return{deserializeFromJson:e=>({hasErrors:!1,value:void 0}),serializeToJson:e=>null}}}var m_=Symbol(`OptionalMethodNotFound`),h_=class{contextualize(e){return new g_(this,e)}},g_=class extends h_{constructor(e,t){super(),A(this,`underylingTypedChannel`),A(this,`converters`),this.underylingTypedChannel=e,this.converters=t}async request(e,t,n){let r=await this.converters.getSendContext(n);return this.underylingTypedChannel.request(e,t,r)}async notify(e,t,n){let r=await this.converters.getSendContext(n);return this.underylingTypedChannel.notify(e,t,r)}registerNotificationHandler(e,t){return this.underylingTypedChannel.registerNotificationHandler(e,async(e,n)=>await t(e,await this.converters.getNewContext(n)))}registerRequestHandler(e,t){return this.underylingTypedChannel.registerRequestHandler(e,async(e,n,r)=>await t(e,n,await this.converters.getNewContext(r)))}},__=class e extends h_{constructor(e,t={}){super(),A(this,`channelCtor`),A(this,`_requestSender`),A(this,`_handler`,new Map),A(this,`_unknownNotificationHandler`,new Set),A(this,`_timeout`),A(this,`sendExceptionDetails`,!1),A(this,`_logger`),A(this,`listeningDeferred`,new s_),A(this,`onListening`,this.listeningDeferred.promise),A(this,`_requestDidErrorEventEmitter`,new r_),A(this,`onRequestDidError`,this._requestDidErrorEventEmitter.event),this.channelCtor=e,this._logger=t.logger,this.sendExceptionDetails=!!t.sendExceptionDetails,this._timeout=a_(1e3,()=>{this._requestSender||console.warn(`"${this.startListen.name}" has not been called within 1 second after construction of this channel. Did you forget to call it?`,this)})}static fromTransport(t,n={}){return new e(f_.createChannel(t,n.logger),n)}startListen(){if(this._requestSender)throw Error(`"${this.startListen.name}" can be called only once, but it already has been called.`);this._timeout&&=(this._timeout.dispose(),void 0),this._requestSender=this.channelCtor.connect({handleRequest:(e,t,n)=>this.handleRequest(e,t,n),handleNotification:(e,t)=>this.handleNotification(e,t)}),this.listeningDeferred.resolve()}checkChannel(e){if(!e)throw Error(`"${this.startListen.name}" must be called before any messages can be sent or received.`);return!0}async handleRequest(e,t,n){let r=this._handler.get(e.method);if(!r)return this._logger&&this._logger.debug({text:`No request handler for "${e.method}".`,data:{requestObject:e}}),{error:{code:n_.methodNotFound,message:`No request handler for "${e.method}".`,data:{method:e.method}}};if(r.kind!=`request`){let t=`"${e.method}" is registered as notification, but was sent as request.`;return this._logger&&this._logger.debug({text:t,data:{requestObject:e}}),{error:{code:n_.invalidRequest,message:t,data:{method:e.method}}}}let i=r.requestType.paramsSerializer.deserializeFromJson(e.params);if(i.hasErrors){let t=`Got invalid params: ${i.errorMessage}`;return this._logger&&this._logger.debug({text:t,data:{requestObject:e,errorMessage:i.errorMessage}}),{error:{code:n_.invalidParams,message:t,data:{errors:i.errorMessage}}}}{let a=i.value,o;try{let e=await r.handler(a,t,n);if(`error`in e||`errorMessage`in e){let t=e.error?r.requestType.errorSerializer.serializeToJson(e.error):void 0;o={error:{code:e.errorCode||n_.genericApplicationError,message:e.errorMessage||`An error was returned`,data:t}}}else o={result:r.requestType.resultSerializer.serializeToJson(e.ok)}}catch(t){t instanceof y_?o={error:{code:t.code,message:t.message}}:(this._logger&&this._logger.warn({text:`An exception was thrown while handling a request: ${t}.`,exception:t,data:{requestObject:e}}),o={error:{code:n_.unexpectedServerError,message:this.sendExceptionDetails?`An exception was thrown while handling a request: ${t}.`:`Server has thrown an unexpected exception`}})}return o}}async handleNotification(e,t){let n=this._handler.get(e.method);if(!n){for(let t of this._unknownNotificationHandler)t(e);this._unknownNotificationHandler.size===0&&this._logger&&this._logger.debug({text:`Unhandled notification "${e.method}"`,data:{requestObject:e}});return}if(n.kind!=`notification`){this._logger&&this._logger.debug({text:`"${e.method}" is registered as request, but was sent as notification.`,data:{requestObject:e}});return}let r=n.notificationType.paramsSerializer.deserializeFromJson(e.params);if(r.hasErrors){this._logger&&this._logger.debug({text:`Got invalid params: ${r}`,data:{requestObject:e,errorMessage:r.errorMessage}});return}let i=r.value;for(let r of n.handlers)try{r(i,t)}catch(t){this._logger&&this._logger.warn({text:`An exception was thrown while handling a notification: ${t}.`,exception:t,data:{requestObject:e}})}}registerUnknownNotificationHandler(e){return o_(this._unknownNotificationHandler,e)}registerRequestHandler(e,t){if(this._handler.get(e.method))throw Error(`Handler with method "${e.method}" already registered.`);return o_(this._handler,e.method,{kind:`request`,requestType:e,handler:t})}registerNotificationHandler(e,t){let n=this._handler.get(e.method);if(!n)n={kind:`notification`,notificationType:e,handlers:new Set},this._handler.set(e.method,n);else{if(n.kind!==`notification`)throw Error(`Method "${e.method}" was already registered as request handler.`);if(n.notificationType!==e)throw Error(`Method "${e.method}" was registered for a different type.`)}return o_(n.handlers,t)}getRegisteredTypes(){let e=[];for(let t of this._handler.values())t.kind===`notification`?e.push(t.notificationType):t.kind===`request`&&e.push(t.requestType);return e}async request(e,t,n){if(!this.checkChannel(this._requestSender))throw Error(`Impossible`);let r=e.paramsSerializer.serializeToJson(t);v_(r);let i=await this._requestSender.sendRequest({method:e.method,params:r},n);if(`error`in i){if(e.isOptional&&i.error.code===n_.methodNotFound)return m_;let t;if(i.error.data!==void 0){let n=e.errorSerializer.deserializeFromJson(i.error.data);if(n.hasErrors)throw Error(n.errorMessage);t=n.value}else t=void 0;let n=new y_(i.error.message,t,i.error.code);throw this._requestDidErrorEventEmitter.fire({error:n}),n}{let t=e.resultSerializer.deserializeFromJson(i.result);if(t.hasErrors)throw Error(`Could not deserialize response: `+t.errorMessage+`

${JSON.stringify(i,null,2)}`);return t.value}}async notify(e,t,n){if(!this.checkChannel(this._requestSender))throw Error();let r=e.paramsSerializer.serializeToJson(t);v_(r),this._requestSender.sendNotification({method:e.method,params:r},n)}};function v_(e){if(e!==null&&Array.isArray(e)&&typeof e!=`object`)throw Error(`Invalid value! Only null, array and object is allowed.`)}var y_=class e extends Error{constructor(t,n,r=n_.genericApplicationError){super(t),A(this,`data`),A(this,`code`),this.data=n,this.code=r,Object.setPrototypeOf(this,e.prototype)}},b_=class e{constructor(e,t,n,r,i=!1){A(this,`method`),A(this,`paramsSerializer`),A(this,`resultSerializer`),A(this,`errorSerializer`),A(this,`isOptional`),A(this,`kind`,`request`),this.method=e,this.paramsSerializer=t,this.resultSerializer=n,this.errorSerializer=r,this.isOptional=i}withMethod(t){return new e(t,this.paramsSerializer,this.resultSerializer,this.errorSerializer)}optional(){return new e(this.method,this.paramsSerializer,this.resultSerializer,this.errorSerializer,!0)}},x_=class e{constructor(e,t){A(this,`method`),A(this,`paramsSerializer`),A(this,`kind`,`notification`),this.method=e,this.paramsSerializer=t}withMethod(t){return new e(t,this.paramsSerializer)}};function j(e){return new b_((e||{}).method,p_.sAny(),p_.sAny(),p_.sAny())}function S_(e){return new x_((e||{}).method,p_.sAny())}var C_=(Cg=Symbol(),wg=class{constructor(e){A(this,`error`),A(this,Cg),this.error=e}},A(wg,`factory`,e=>new wg(e)),wg);function w_(e){let t={};for(let[n,r]of Object.entries(e)){let e=r.method?r.method:n;t[n]=r.withMethod(e)}return t}var T_=class e{constructor(e=[],t,n){A(this,`tags`),A(this,`server`),A(this,`client`),this.tags=e,this.server=t,this.client=n}_onlyDesignTime(){return Error(`This property is not meant to be accessed at runtime`)}get TContractObject(){throw this._onlyDesignTime()}get TClientInterface(){throw this._onlyDesignTime()}get TServerInterface(){throw this._onlyDesignTime()}get TClientHandler(){throw this._onlyDesignTime()}get TServerHandler(){throw this._onlyDesignTime()}get TTags(){throw this._onlyDesignTime()}getInterface(e,t,n,r){let i=this.buildCounterpart(e,n),a=this.registerHandlers(e,t,r,i);return{counterpart:i,dispose:()=>a.dispose()}}buildCounterpart(e,t){let n={};for(let[r,i]of Object.entries(t)){let t;t=i.kind===`request`?i.isOptional?async(t,n)=>{t===void 0&&(t={});try{return await e.request(i,t,n)}catch(e){if(e&&e.code===n_.methodNotFound)return m_;throw e}}:(t,n)=>(t===void 0&&(t={}),e.request(i,t,n)):(t,n)=>(t===void 0&&(t={}),e.notify(i,t,n)),n[r]=t}return n}registerHandlers(e,t,n,r){let i=[];for(let[a,o]of Object.entries(t))if(o.kind===`request`){let t=n[a];if(!t)continue;let s=this.createRequestHandler(r,t);i.push(e.registerRequestHandler(o,s))}else{let t=n[a];t&&i.push(e.registerNotificationHandler(o,(e,n)=>{t(e,{context:n,counterpart:r})}))}return{dispose:()=>i.forEach(e=>e.dispose())}}createRequestHandler(e,t){return async(n,r,i)=>{let a=await t(n,{context:i,counterpart:e,newErr:C_.factory,requestId:r});return a instanceof C_?a.error:{ok:a}}}static getServerFromStream(e,t,n,r){let i=__.fromTransport(t,n),{server:a}=e.getServer(i,r);return i.startListen(),{channel:i,server:a}}static registerServerToStream(e,t,n,r){let i=__.fromTransport(t,n),{client:a}=e.registerServer(i,r);return i.startListen(),{channel:i,client:a}}getServer(e,t){let{counterpart:n,dispose:r}=this.getInterface(e,this.client,this.server,t);return{server:n,dispose:r}}registerServer(e,t){let{counterpart:n,dispose:r}=this.getInterface(e,this.server,this.client,t);return{client:n,dispose:r}}withContext(){return new e(this.tags,this.server,this.client)}},E_=(function(e){return e.Comment=`comment`,e.Imports=`imports`,e.Region=`region`,e})({}),e1=(function(e){return e[e.File=1]=`File`,e[e.Module=2]=`Module`,e[e.Namespace=3]=`Namespace`,e[e.Package=4]=`Package`,e[e.Class=5]=`Class`,e[e.Method=6]=`Method`,e[e.Property=7]=`Property`,e[e.Field=8]=`Field`,e[e.Constructor=9]=`Constructor`,e[e.Enum=10]=`Enum`,e[e.Interface=11]=`Interface`,e[e.Function=12]=`Function`,e[e.Variable=13]=`Variable`,e[e.Constant=14]=`Constant`,e[e.String=15]=`String`,e[e.Number=16]=`Number`,e[e.Boolean=17]=`Boolean`,e[e.Array=18]=`Array`,e[e.Object=19]=`Object`,e[e.Key=20]=`Key`,e[e.Null=21]=`Null`,e[e.EnumMember=22]=`EnumMember`,e[e.Struct=23]=`Struct`,e[e.Event=24]=`Event`,e[e.Operator=25]=`Operator`,e[e.TypeParameter=26]=`TypeParameter`,e})({}),t1=(function(e){return e[e.Deprecated=1]=`Deprecated`,e})({}),n1=(function(e){return e[e.Type=1]=`Type`,e[e.Parameter=2]=`Parameter`,e})({}),r1=(function(e){return e[e.Text=1]=`Text`,e[e.Method=2]=`Method`,e[e.Function=3]=`Function`,e[e.Constructor=4]=`Constructor`,e[e.Field=5]=`Field`,e[e.Variable=6]=`Variable`,e[e.Class=7]=`Class`,e[e.Interface=8]=`Interface`,e[e.Module=9]=`Module`,e[e.Property=10]=`Property`,e[e.Unit=11]=`Unit`,e[e.Value=12]=`Value`,e[e.Enum=13]=`Enum`,e[e.Keyword=14]=`Keyword`,e[e.Snippet=15]=`Snippet`,e[e.Color=16]=`Color`,e[e.File=17]=`File`,e[e.Reference=18]=`Reference`,e[e.Folder=19]=`Folder`,e[e.EnumMember=20]=`EnumMember`,e[e.Constant=21]=`Constant`,e[e.Struct=22]=`Struct`,e[e.Event=23]=`Event`,e[e.Operator=24]=`Operator`,e[e.TypeParameter=25]=`TypeParameter`,e})({}),i1=(function(e){return e[e.Deprecated=1]=`Deprecated`,e})({}),a1=(function(e){return e[e.PlainText=1]=`PlainText`,e[e.Snippet=2]=`Snippet`,e})({}),o1=(function(e){return e[e.Text=1]=`Text`,e[e.Read=2]=`Read`,e[e.Write=3]=`Write`,e})({}),s1=(function(e){return e.Empty=``,e.QuickFix=`quickfix`,e.Refactor=`refactor`,e.RefactorExtract=`refactor.extract`,e.RefactorInline=`refactor.inline`,e.RefactorRewrite=`refactor.rewrite`,e.Source=`source`,e.SourceOrganizeImports=`source.organizeImports`,e.SourceFixAll=`source.fixAll`,e})({}),c1=(function(e){return e[e.Error=1]=`Error`,e[e.Warning=2]=`Warning`,e[e.Information=3]=`Information`,e[e.Hint=4]=`Hint`,e})({}),l1=(function(e){return e[e.Unnecessary=1]=`Unnecessary`,e[e.Deprecated=2]=`Deprecated`,e})({}),u1=(function(e){return e[e.Invoked=1]=`Invoked`,e[e.TriggerCharacter=2]=`TriggerCharacter`,e[e.TriggerForIncompleteCompletions=3]=`TriggerForIncompleteCompletions`,e})({}),d1=(function(e){return e[e.Invoked=1]=`Invoked`,e[e.TriggerCharacter=2]=`TriggerCharacter`,e[e.ContentChange=3]=`ContentChange`,e})({}),f1=(function(e){return e[e.Invoked=1]=`Invoked`,e[e.Automatic=2]=`Automatic`,e})({}),M=class{constructor(e){this.method=e}},p1={textDocumentImplementation:new M(`textDocument/implementation`),textDocumentTypeDefinition:new M(`textDocument/typeDefinition`),textDocumentDocumentColor:new M(`textDocument/documentColor`),textDocumentColorPresentation:new M(`textDocument/colorPresentation`),textDocumentFoldingRange:new M(`textDocument/foldingRange`),textDocumentDeclaration:new M(`textDocument/declaration`),textDocumentSelectionRange:new M(`textDocument/selectionRange`),textDocumentPrepareCallHierarchy:new M(`textDocument/prepareCallHierarchy`),textDocumentSemanticTokensFull:new M(`textDocument/semanticTokens/full`),textDocumentSemanticTokensFullDelta:new M(`textDocument/semanticTokens/full/delta`),textDocumentLinkedEditingRange:new M(`textDocument/linkedEditingRange`),workspaceWillCreateFiles:new M(`workspace/willCreateFiles`),workspaceWillRenameFiles:new M(`workspace/willRenameFiles`),workspaceWillDeleteFiles:new M(`workspace/willDeleteFiles`),textDocumentMoniker:new M(`textDocument/moniker`),textDocumentPrepareTypeHierarchy:new M(`textDocument/prepareTypeHierarchy`),textDocumentInlineValue:new M(`textDocument/inlineValue`),textDocumentInlayHint:new M(`textDocument/inlayHint`),textDocumentDiagnostic:new M(`textDocument/diagnostic`),textDocumentInlineCompletion:new M(`textDocument/inlineCompletion`),textDocumentWillSaveWaitUntil:new M(`textDocument/willSaveWaitUntil`),textDocumentCompletion:new M(`textDocument/completion`),textDocumentHover:new M(`textDocument/hover`),textDocumentSignatureHelp:new M(`textDocument/signatureHelp`),textDocumentDefinition:new M(`textDocument/definition`),textDocumentReferences:new M(`textDocument/references`),textDocumentDocumentHighlight:new M(`textDocument/documentHighlight`),textDocumentDocumentSymbol:new M(`textDocument/documentSymbol`),textDocumentCodeAction:new M(`textDocument/codeAction`),workspaceSymbol:new M(`workspace/symbol`),textDocumentCodeLens:new M(`textDocument/codeLens`),textDocumentDocumentLink:new M(`textDocument/documentLink`),textDocumentFormatting:new M(`textDocument/formatting`),textDocumentRangeFormatting:new M(`textDocument/rangeFormatting`),textDocumentRangesFormatting:new M(`textDocument/rangesFormatting`),textDocumentOnTypeFormatting:new M(`textDocument/onTypeFormatting`),textDocumentRename:new M(`textDocument/rename`),workspaceExecuteCommand:new M(`workspace/executeCommand`),workspaceDidCreateFiles:new M(`workspace/didCreateFiles`),workspaceDidRenameFiles:new M(`workspace/didRenameFiles`),workspaceDidDeleteFiles:new M(`workspace/didDeleteFiles`),workspaceDidChangeConfiguration:new M(`workspace/didChangeConfiguration`),textDocumentDidOpen:new M(`textDocument/didOpen`),textDocumentDidChange:new M(`textDocument/didChange`),textDocumentDidClose:new M(`textDocument/didClose`),textDocumentDidSave:new M(`textDocument/didSave`),textDocumentWillSave:new M(`textDocument/willSave`),workspaceDidChangeWatchedFiles:new M(`workspace/didChangeWatchedFiles`)};(function(e){let t=w_(e.server),n=w_(e.client);return new T_(e.tags||[],t,n)})({server:{textDocumentImplementation:j({method:`textDocument/implementation`}),textDocumentTypeDefinition:j({method:`textDocument/typeDefinition`}),textDocumentDocumentColor:j({method:`textDocument/documentColor`}),textDocumentColorPresentation:j({method:`textDocument/colorPresentation`}),textDocumentFoldingRange:j({method:`textDocument/foldingRange`}),textDocumentDeclaration:j({method:`textDocument/declaration`}),textDocumentSelectionRange:j({method:`textDocument/selectionRange`}),textDocumentPrepareCallHierarchy:j({method:`textDocument/prepareCallHierarchy`}),callHierarchyIncomingCalls:j({method:`callHierarchy/incomingCalls`}),callHierarchyOutgoingCalls:j({method:`callHierarchy/outgoingCalls`}),textDocumentSemanticTokensFull:j({method:`textDocument/semanticTokens/full`}),textDocumentSemanticTokensFullDelta:j({method:`textDocument/semanticTokens/full/delta`}),textDocumentSemanticTokensRange:j({method:`textDocument/semanticTokens/range`}),textDocumentLinkedEditingRange:j({method:`textDocument/linkedEditingRange`}),workspaceWillCreateFiles:j({method:`workspace/willCreateFiles`}),workspaceWillRenameFiles:j({method:`workspace/willRenameFiles`}),workspaceWillDeleteFiles:j({method:`workspace/willDeleteFiles`}),textDocumentMoniker:j({method:`textDocument/moniker`}),textDocumentPrepareTypeHierarchy:j({method:`textDocument/prepareTypeHierarchy`}),typeHierarchySupertypes:j({method:`typeHierarchy/supertypes`}),typeHierarchySubtypes:j({method:`typeHierarchy/subtypes`}),textDocumentInlineValue:j({method:`textDocument/inlineValue`}),textDocumentInlayHint:j({method:`textDocument/inlayHint`}),inlayHintResolve:j({method:`inlayHint/resolve`}),textDocumentDiagnostic:j({method:`textDocument/diagnostic`}),workspaceDiagnostic:j({method:`workspace/diagnostic`}),textDocumentInlineCompletion:j({method:`textDocument/inlineCompletion`}),initialize:j({method:`initialize`}),shutdown:j({method:`shutdown`}),textDocumentWillSaveWaitUntil:j({method:`textDocument/willSaveWaitUntil`}),textDocumentCompletion:j({method:`textDocument/completion`}),completionItemResolve:j({method:`completionItem/resolve`}),textDocumentHover:j({method:`textDocument/hover`}),textDocumentSignatureHelp:j({method:`textDocument/signatureHelp`}),textDocumentDefinition:j({method:`textDocument/definition`}),textDocumentReferences:j({method:`textDocument/references`}),textDocumentDocumentHighlight:j({method:`textDocument/documentHighlight`}),textDocumentDocumentSymbol:j({method:`textDocument/documentSymbol`}),textDocumentCodeAction:j({method:`textDocument/codeAction`}),codeActionResolve:j({method:`codeAction/resolve`}),workspaceSymbol:j({method:`workspace/symbol`}),workspaceSymbolResolve:j({method:`workspaceSymbol/resolve`}),textDocumentCodeLens:j({method:`textDocument/codeLens`}),codeLensResolve:j({method:`codeLens/resolve`}),textDocumentDocumentLink:j({method:`textDocument/documentLink`}),documentLinkResolve:j({method:`documentLink/resolve`}),textDocumentFormatting:j({method:`textDocument/formatting`}),textDocumentRangeFormatting:j({method:`textDocument/rangeFormatting`}),textDocumentRangesFormatting:j({method:`textDocument/rangesFormatting`}),textDocumentOnTypeFormatting:j({method:`textDocument/onTypeFormatting`}),textDocumentRename:j({method:`textDocument/rename`}),textDocumentPrepareRename:j({method:`textDocument/prepareRename`}),workspaceExecuteCommand:j({method:`workspace/executeCommand`}),workspaceDidChangeWorkspaceFolders:S_({method:`workspace/didChangeWorkspaceFolders`}),windowWorkDoneProgressCancel:S_({method:`window/workDoneProgress/cancel`}),workspaceDidCreateFiles:S_({method:`workspace/didCreateFiles`}),workspaceDidRenameFiles:S_({method:`workspace/didRenameFiles`}),workspaceDidDeleteFiles:S_({method:`workspace/didDeleteFiles`}),notebookDocumentDidOpen:S_({method:`notebookDocument/didOpen`}),notebookDocumentDidChange:S_({method:`notebookDocument/didChange`}),notebookDocumentDidSave:S_({method:`notebookDocument/didSave`}),notebookDocumentDidClose:S_({method:`notebookDocument/didClose`}),initialized:S_({method:`initialized`}),exit:S_({method:`exit`}),workspaceDidChangeConfiguration:S_({method:`workspace/didChangeConfiguration`}),textDocumentDidOpen:S_({method:`textDocument/didOpen`}),textDocumentDidChange:S_({method:`textDocument/didChange`}),textDocumentDidClose:S_({method:`textDocument/didClose`}),textDocumentDidSave:S_({method:`textDocument/didSave`}),textDocumentWillSave:S_({method:`textDocument/willSave`}),workspaceDidChangeWatchedFiles:S_({method:`workspace/didChangeWatchedFiles`}),setTrace:S_({method:`$/setTrace`}),cancelRequest:S_({method:`$/cancelRequest`}),progress:S_({method:`$/progress`})},client:{workspaceWorkspaceFolders:j({method:`workspace/workspaceFolders`}).optional(),workspaceConfiguration:j({method:`workspace/configuration`}).optional(),workspaceFoldingRangeRefresh:j({method:`workspace/foldingRange/refresh`}).optional(),windowWorkDoneProgressCreate:j({method:`window/workDoneProgress/create`}).optional(),workspaceSemanticTokensRefresh:j({method:`workspace/semanticTokens/refresh`}).optional(),windowShowDocument:j({method:`window/showDocument`}).optional(),workspaceInlineValueRefresh:j({method:`workspace/inlineValue/refresh`}).optional(),workspaceInlayHintRefresh:j({method:`workspace/inlayHint/refresh`}).optional(),workspaceDiagnosticRefresh:j({method:`workspace/diagnostic/refresh`}).optional(),clientRegisterCapability:j({method:`client/registerCapability`}).optional(),clientUnregisterCapability:j({method:`client/unregisterCapability`}).optional(),windowShowMessageRequest:j({method:`window/showMessageRequest`}).optional(),workspaceCodeLensRefresh:j({method:`workspace/codeLens/refresh`}).optional(),workspaceApplyEdit:j({method:`workspace/applyEdit`}).optional(),windowShowMessage:S_({method:`window/showMessage`}),windowLogMessage:S_({method:`window/logMessage`}),telemetryEvent:S_({method:`telemetry/event`}),textDocumentPublishDiagnostics:S_({method:`textDocument/publishDiagnostics`}),logTrace:S_({method:`$/logTrace`}),cancelRequest:S_({method:`$/cancelRequest`}),progress:S_({method:`$/progress`})}}),Tg=class{constructor(){A(this,`_store`,new m1)}dispose(){this._store.dispose()}_register(e){if(e===this)throw Error(`Cannot register a disposable on itself!`);return this._store.add(e)}},A(Tg,`None`,Object.freeze({dispose(){}}));var m1=(Eg=class{constructor(){A(this,`_toDispose`,new Set),A(this,`_isDisposed`,!1)}dispose(){this._isDisposed||(this._isDisposed=!0,this.clear())}clear(){if(this._toDispose.size!==0)try{for(let e of this._toDispose)e.dispose()}finally{this._toDispose.clear()}}add(e){if(!e)return e;if(e===this)throw Error(`Cannot register a disposable on itself!`);return this._isDisposed?Eg.DISABLE_DISPOSED_WARNING||console.warn(Error(`Trying to add a disposable to a DisposableStore that has already been disposed of. The added object will be leaked!`).stack):this._toDispose.add(e),e}},A(Eg,`DISABLE_DISPOSED_WARNING`,!1),Eg);s1.Empty,s1.QuickFix,s1.Refactor,s1.RefactorExtract,s1.RefactorInline,s1.RefactorRewrite,s1.Source,s1.SourceOrganizeImports,s1.SourceFixAll,o.CodeActionTriggerType.Invoke,f1.Invoked,o.CodeActionTriggerType.Auto,f1.Automatic,r1.Text,o.CompletionItemKind.Text,r1.Method,o.CompletionItemKind.Method,r1.Function,o.CompletionItemKind.Function,r1.Constructor,o.CompletionItemKind.Constructor,r1.Field,o.CompletionItemKind.Field,r1.Variable,o.CompletionItemKind.Variable,r1.Class,o.CompletionItemKind.Class,r1.Interface,o.CompletionItemKind.Interface,r1.Module,o.CompletionItemKind.Module,r1.Property,o.CompletionItemKind.Property,r1.Unit,o.CompletionItemKind.Unit,r1.Value,o.CompletionItemKind.Value,r1.Enum,o.CompletionItemKind.Enum,r1.Keyword,o.CompletionItemKind.Keyword,r1.Snippet,o.CompletionItemKind.Snippet,r1.Color,o.CompletionItemKind.Color,r1.File,o.CompletionItemKind.File,r1.Reference,o.CompletionItemKind.Reference,r1.Folder,o.CompletionItemKind.Folder,r1.EnumMember,o.CompletionItemKind.EnumMember,r1.Constant,o.CompletionItemKind.Constant,r1.Struct,o.CompletionItemKind.Struct,r1.Event,o.CompletionItemKind.Event,r1.Operator,o.CompletionItemKind.Operator,r1.TypeParameter,o.CompletionItemKind.TypeParameter,i1.Deprecated,o.CompletionItemTag.Deprecated,o.CompletionTriggerKind.Invoke,u1.Invoked,o.CompletionTriggerKind.TriggerCharacter,u1.TriggerCharacter,o.CompletionTriggerKind.TriggerForIncompleteCompletions,u1.TriggerForIncompleteCompletions,a1.Snippet,o.CompletionItemInsertTextRule.InsertAsSnippet,e1.File,o.SymbolKind.File,e1.Module,o.SymbolKind.Module,e1.Namespace,o.SymbolKind.Namespace,e1.Package,o.SymbolKind.Package,e1.Class,o.SymbolKind.Class,e1.Method,o.SymbolKind.Method,e1.Property,o.SymbolKind.Property,e1.Field,o.SymbolKind.Field,e1.Constructor,o.SymbolKind.Constructor,e1.Enum,o.SymbolKind.Enum,e1.Interface,o.SymbolKind.Interface,e1.Function,o.SymbolKind.Function,e1.Variable,o.SymbolKind.Variable,e1.Constant,o.SymbolKind.Constant,e1.String,o.SymbolKind.String,e1.Number,o.SymbolKind.Number,e1.Boolean,o.SymbolKind.Boolean,e1.Array,o.SymbolKind.Array,e1.Object,o.SymbolKind.Object,e1.Key,o.SymbolKind.Key,e1.Null,o.SymbolKind.Null,e1.EnumMember,o.SymbolKind.EnumMember,e1.Struct,o.SymbolKind.Struct,e1.Event,o.SymbolKind.Event,e1.Operator,o.SymbolKind.Operator,e1.TypeParameter,o.SymbolKind.TypeParameter,t1.Deprecated,o.SymbolTag.Deprecated,o1.Text,o.DocumentHighlightKind.Text,o1.Read,o.DocumentHighlightKind.Read,o1.Write,o.DocumentHighlightKind.Write,E_.Comment,o.FoldingRangeKind.Comment,E_.Imports,o.FoldingRangeKind.Imports,E_.Region,o.FoldingRangeKind.Region,r.Error,c1.Error,r.Warning,c1.Warning,r.Info,c1.Information,r.Hint,c1.Hint,c1.Error,r.Error,c1.Warning,r.Warning,c1.Information,r.Info,c1.Hint,r.Hint,l1.Unnecessary,a.Unnecessary,l1.Deprecated,a.Deprecated,o.SignatureHelpTriggerKind.Invoke,d1.Invoked,o.SignatureHelpTriggerKind.TriggerCharacter,d1.TriggerCharacter,o.SignatureHelpTriggerKind.ContentChange,d1.ContentChange,n1.Type,o.InlayHintKind.Type,n1.Parameter,o.InlayHintKind.Parameter,new Map([...Object.values(p1)].map(e=>[e.method,e])),typeof WebSocket<`u`||(typeof MozWebSocket<`u`?MozWebSocket:typeof global<`u`?global.WebSocket||global.MozWebSocket:typeof window<`u`?window.WebSocket||window.MozWebSocket:typeof self<`u`&&(self.WebSocket||self.MozWebSocket));var h1={},g1={},_1=class e{static getOrCreate(t){return g1[t]||(g1[t]=new e(t)),g1[t]}constructor(e){this._languageId=e,this._loadingTriggered=!1,this._lazyLoadPromise=new Promise((e,t)=>{this._lazyLoadPromiseResolve=e,this._lazyLoadPromiseReject=t})}load(){return this._loadingTriggered||(this._loadingTriggered=!0,h1[this._languageId].loader().then(e=>this._lazyLoadPromiseResolve(e),e=>this._lazyLoadPromiseReject(e))),this._lazyLoadPromise}};function N(e){let t=e.id;h1[t]=e,o.register(e);let n=_1.getOrCreate(t);o.registerTokensProviderFactory(t,{create:async()=>(await n.load()).language}),o.onLanguageEncountered(t,async()=>{let e=await n.load();o.setLanguageConfiguration(t,e.conf)})}N({id:`abap`,extensions:[`.abap`],aliases:[`abap`,`ABAP`],loader:()=>l(()=>import(`./abap-08VXUWAP.js`),[])}),N({id:`apex`,extensions:[`.cls`],aliases:[`Apex`,`apex`],mimetypes:[`text/x-apex-source`,`text/x-apex`],loader:()=>l(()=>import(`./apex-BWPQTe0t.js`),[])}),N({id:`azcli`,extensions:[`.azcli`],aliases:[`Azure CLI`,`azcli`],loader:()=>l(()=>import(`./azcli-Bc_sGQ0U.js`),[])}),N({id:`bat`,extensions:[`.bat`,`.cmd`],aliases:[`Batch`,`bat`],loader:()=>l(()=>import(`./bat-i0X4ZdIN.js`),[])}),N({id:`bicep`,extensions:[`.bicep`],aliases:[`Bicep`],loader:()=>l(()=>import(`./bicep-dWFmsjvo.js`),[])}),N({id:`cameligo`,extensions:[`.mligo`],aliases:[`Cameligo`],loader:()=>l(()=>import(`./cameligo-DMUM7wLl.js`),[])}),N({id:`clojure`,extensions:[`.clj`,`.cljs`,`.cljc`,`.edn`],aliases:[`clojure`,`Clojure`],loader:()=>l(()=>import(`./clojure-Cm7r79vr.js`),[])}),N({id:`coffeescript`,extensions:[`.coffee`],aliases:[`CoffeeScript`,`coffeescript`,`coffee`],mimetypes:[`text/x-coffeescript`,`text/coffeescript`],loader:()=>l(()=>import(`./coffee-Ba7i2nA0.js`),[])}),N({id:`c`,extensions:[`.c`,`.h`],aliases:[`C`,`c`],loader:()=>l(()=>import(`./cpp-C7h46wYY.js`),[])}),N({id:`cpp`,extensions:[`.cpp`,`.cc`,`.cxx`,`.hpp`,`.hh`,`.hxx`],aliases:[`C++`,`Cpp`,`cpp`],loader:()=>l(()=>import(`./cpp-C7h46wYY.js`),[])}),N({id:`csharp`,extensions:[`.cs`,`.csx`,`.cake`],aliases:[`C#`,`csharp`],loader:()=>l(()=>import(`./csharp-BKxtCVv1.js`),[])}),N({id:`csp`,extensions:[`.csp`],aliases:[`CSP`,`csp`],loader:()=>l(()=>import(`./csp-bTuwJoIa.js`),[])}),N({id:`css`,extensions:[`.css`],aliases:[`CSS`,`css`],mimetypes:[`text/css`],loader:()=>l(()=>import(`./css-DIMkf-bt.js`),[])}),N({id:`cypher`,extensions:[`.cypher`,`.cyp`],aliases:[`Cypher`,`OpenCypher`],loader:()=>l(()=>import(`./cypher-CVaqCwHa.js`),[])}),N({id:`dart`,extensions:[`.dart`],aliases:[`Dart`,`dart`],mimetypes:[`text/x-dart-source`,`text/x-dart`],loader:()=>l(()=>import(`./dart-onAF5SnQ.js`),[])}),N({id:`dockerfile`,extensions:[`.dockerfile`],filenames:[`Dockerfile`],aliases:[`Dockerfile`],loader:()=>l(()=>import(`./dockerfile-DZFCIeNp.js`),[])}),N({id:`ecl`,extensions:[`.ecl`],aliases:[`ECL`,`Ecl`,`ecl`],loader:()=>l(()=>import(`./ecl-94qehhXe.js`),[])}),N({id:`elixir`,extensions:[`.ex`,`.exs`],aliases:[`Elixir`,`elixir`,`ex`],loader:()=>l(()=>import(`./elixir-DLKbichz.js`),[])}),N({id:`flow9`,extensions:[`.flow`],aliases:[`Flow9`,`Flow`,`flow9`,`flow`],loader:()=>l(()=>import(`./flow9-C5_-GSwl.js`),[])}),N({id:`fsharp`,extensions:[`.fs`,`.fsi`,`.ml`,`.mli`,`.fsx`,`.fsscript`],aliases:[`F#`,`FSharp`,`fsharp`],loader:()=>l(()=>import(`./fsharp-C8Ef5oNN.js`),[])}),N({id:`freemarker2`,extensions:[`.ftl`,`.ftlh`,`.ftlx`],aliases:[`FreeMarker2`,`Apache FreeMarker2`],loader:()=>l(()=>import(`./freemarker2-Bf3f6YnD.js`).then(e=>e.TagAutoInterpolationDollar),__vite__mapDeps([0,1,2]))}),N({id:`freemarker2.tag-angle.interpolation-dollar`,aliases:[`FreeMarker2 (Angle/Dollar)`,`Apache FreeMarker2 (Angle/Dollar)`],loader:()=>l(()=>import(`./freemarker2-Bf3f6YnD.js`).then(e=>e.TagAngleInterpolationDollar),__vite__mapDeps([0,1,2]))}),N({id:`freemarker2.tag-bracket.interpolation-dollar`,aliases:[`FreeMarker2 (Bracket/Dollar)`,`Apache FreeMarker2 (Bracket/Dollar)`],loader:()=>l(()=>import(`./freemarker2-Bf3f6YnD.js`).then(e=>e.TagBracketInterpolationDollar),__vite__mapDeps([0,1,2]))}),N({id:`freemarker2.tag-angle.interpolation-bracket`,aliases:[`FreeMarker2 (Angle/Bracket)`,`Apache FreeMarker2 (Angle/Bracket)`],loader:()=>l(()=>import(`./freemarker2-Bf3f6YnD.js`).then(e=>e.TagAngleInterpolationBracket),__vite__mapDeps([0,1,2]))}),N({id:`freemarker2.tag-bracket.interpolation-bracket`,aliases:[`FreeMarker2 (Bracket/Bracket)`,`Apache FreeMarker2 (Bracket/Bracket)`],loader:()=>l(()=>import(`./freemarker2-Bf3f6YnD.js`).then(e=>e.TagBracketInterpolationBracket),__vite__mapDeps([0,1,2]))}),N({id:`freemarker2.tag-auto.interpolation-dollar`,aliases:[`FreeMarker2 (Auto/Dollar)`,`Apache FreeMarker2 (Auto/Dollar)`],loader:()=>l(()=>import(`./freemarker2-Bf3f6YnD.js`).then(e=>e.TagAutoInterpolationDollar),__vite__mapDeps([0,1,2]))}),N({id:`freemarker2.tag-auto.interpolation-bracket`,aliases:[`FreeMarker2 (Auto/Bracket)`,`Apache FreeMarker2 (Auto/Bracket)`],loader:()=>l(()=>import(`./freemarker2-Bf3f6YnD.js`).then(e=>e.TagAutoInterpolationBracket),__vite__mapDeps([0,1,2]))}),N({id:`go`,extensions:[`.go`],aliases:[`Go`],loader:()=>l(()=>import(`./go-C-y9NEjX.js`),[])}),N({id:`graphql`,extensions:[`.graphql`,`.gql`],aliases:[`GraphQL`,`graphql`,`gql`],mimetypes:[`application/graphql`],loader:()=>l(()=>import(`./graphql-fmXr3nnJ.js`),[])}),N({id:`handlebars`,extensions:[`.handlebars`,`.hbs`],aliases:[`Handlebars`,`handlebars`,`hbs`],mimetypes:[`text/x-handlebars-template`],loader:()=>l(()=>import(`./handlebars-CcWNDO6j.js`),__vite__mapDeps([3,1,2]))}),N({id:`hcl`,extensions:[`.tf`,`.tfvars`,`.hcl`],aliases:[`Terraform`,`tf`,`HCL`,`hcl`],loader:()=>l(()=>import(`./hcl-CpzslTdj.js`),[])}),N({id:`html`,extensions:[`.html`,`.htm`,`.shtml`,`.xhtml`,`.mdoc`,`.jsp`,`.asp`,`.aspx`,`.jshtm`],aliases:[`HTML`,`htm`,`html`,`xhtml`],mimetypes:[`text/html`,`text/x-jshtm`,`text/template`,`text/ng-template`],loader:()=>l(()=>import(`./html-CsOsdYiq.js`),__vite__mapDeps([4,1,2]))}),N({id:`ini`,extensions:[`.ini`,`.properties`,`.gitconfig`],filenames:[`config`,`.gitattributes`,`.gitconfig`,`.editorconfig`],aliases:[`Ini`,`ini`],loader:()=>l(()=>import(`./ini-rItnaP01.js`),[])}),N({id:`java`,extensions:[`.java`,`.jav`],aliases:[`Java`,`java`],mimetypes:[`text/x-java-source`,`text/x-java`],loader:()=>l(()=>import(`./java-BEtHBSE6.js`),[])}),N({id:`javascript`,extensions:[`.js`,`.es6`,`.jsx`,`.mjs`,`.cjs`],firstLine:`^#!.*\\bnode`,filenames:[`jakefile`],aliases:[`JavaScript`,`javascript`,`js`],mimetypes:[`text/javascript`],loader:()=>l(()=>import(`./javascript-DS8uVmM6.js`),__vite__mapDeps([5,6,1,2]))}),N({id:`julia`,extensions:[`.jl`],aliases:[`julia`,`Julia`],loader:()=>l(()=>import(`./julia-Bri6UV-V.js`),[])}),N({id:`kotlin`,extensions:[`.kt`,`.kts`],aliases:[`Kotlin`,`kotlin`],mimetypes:[`text/x-kotlin-source`,`text/x-kotlin`],loader:()=>l(()=>import(`./kotlin-BOotOW0E.js`),[])}),N({id:`less`,extensions:[`.less`],aliases:[`Less`,`less`],mimetypes:[`text/x-less`,`text/less`],loader:()=>l(()=>import(`./less-B9JPFI3C.js`),[])}),N({id:`lexon`,extensions:[`.lex`],aliases:[`Lexon`],loader:()=>l(()=>import(`./lexon-CfSJPG6W.js`),[])}),N({id:`lua`,extensions:[`.lua`],aliases:[`Lua`,`lua`],loader:()=>l(()=>import(`./lua-CsQS60Ue.js`),[])}),N({id:`liquid`,extensions:[`.liquid`,`.html.liquid`],aliases:[`Liquid`,`liquid`],mimetypes:[`application/liquid`],loader:()=>l(()=>import(`./liquid-ifDS2x9G.js`),__vite__mapDeps([7,1,2]))}),N({id:`m3`,extensions:[`.m3`,`.i3`,`.mg`,`.ig`],aliases:[`Modula-3`,`Modula3`,`modula3`,`m3`],loader:()=>l(()=>import(`./m3-D-oSqn_W.js`),[])}),N({id:`markdown`,extensions:[`.md`,`.markdown`,`.mdown`,`.mkdn`,`.mkd`,`.mdwn`,`.mdtxt`,`.mdtext`],aliases:[`Markdown`,`markdown`],loader:()=>l(()=>import(`./markdown-Cimd5fb3.js`),[])}),N({id:`mdx`,extensions:[`.mdx`],aliases:[`MDX`,`mdx`],loader:()=>l(()=>import(`./mdx-C0-QAkH3.js`),__vite__mapDeps([8,1,2]))}),N({id:`mips`,extensions:[`.s`],aliases:[`MIPS`,`MIPS-V`],mimetypes:[`text/x-mips`,`text/mips`,`text/plaintext`],loader:()=>l(()=>import(`./mips-CIPQ_RoX.js`),[])}),N({id:`msdax`,extensions:[`.dax`,`.msdax`],aliases:[`DAX`,`MSDAX`],loader:()=>l(()=>import(`./msdax-DauUninz.js`),[])}),N({id:`mysql`,extensions:[],aliases:[`MySQL`,`mysql`],loader:()=>l(()=>import(`./mysql-SOo6toE5.js`),[])}),N({id:`objective-c`,extensions:[`.m`],aliases:[`Objective-C`],loader:()=>l(()=>import(`./objective-c-FvmIjYaQ.js`),[])}),N({id:`pascal`,extensions:[`.pas`,`.p`,`.pp`],aliases:[`Pascal`,`pas`],mimetypes:[`text/x-pascal-source`,`text/x-pascal`],loader:()=>l(()=>import(`./pascal-DrH0SRf2.js`),[])}),N({id:`pascaligo`,extensions:[`.ligo`],aliases:[`Pascaligo`,`ligo`],loader:()=>l(()=>import(`./pascaligo-D-ptJ9y-.js`),[])}),N({id:`perl`,extensions:[`.pl`,`.pm`],aliases:[`Perl`,`pl`],loader:()=>l(()=>import(`./perl-oz_6vUea.js`),[])}),N({id:`pgsql`,extensions:[],aliases:[`PostgreSQL`,`postgres`,`pg`,`postgre`],loader:()=>l(()=>import(`./pgsql-DTj74zXo.js`),[])}),N({id:`php`,extensions:[`.php`,`.php4`,`.php5`,`.phtml`,`.ctp`],aliases:[`PHP`,`php`],mimetypes:[`application/x-php`],loader:()=>l(()=>import(`./php-nr791fC2.js`),[])}),N({id:`pla`,extensions:[`.pla`],loader:()=>l(()=>import(`./pla-CopQ2nXW.js`),[])}),N({id:`postiats`,extensions:[`.dats`,`.sats`,`.hats`],aliases:[`ATS`,`ATS/Postiats`],loader:()=>l(()=>import(`./postiats-43DmfD33.js`),[])}),N({id:`powerquery`,extensions:[`.pq`,`.pqm`],aliases:[`PQ`,`M`,`Power Query`,`Power Query M`],loader:()=>l(()=>import(`./powerquery-D3hlyOfw.js`),[])}),N({id:`powershell`,extensions:[`.ps1`,`.psm1`,`.psd1`],aliases:[`PowerShell`,`powershell`,`ps`,`ps1`],loader:()=>l(()=>import(`./powershell-DmHpPYUd.js`),[])}),N({id:`proto`,extensions:[`.proto`],aliases:[`protobuf`,`Protocol Buffers`],loader:()=>l(()=>import(`./protobuf-C531GsRP.js`),[])}),N({id:`pug`,extensions:[`.jade`,`.pug`],aliases:[`Pug`,`Jade`,`jade`],loader:()=>l(()=>import(`./pug-Z5eAx3Zn.js`),[])}),N({id:`python`,extensions:[`.py`,`.rpy`,`.pyw`,`.cpy`,`.gyp`,`.gypi`],aliases:[`Python`,`py`],firstLine:`^#!/.*\\bpython[0-9.-]*\\b`,loader:()=>l(()=>import(`./python-DIyzAYNS.js`),__vite__mapDeps([9,1,2]))}),N({id:`qsharp`,extensions:[`.qs`],aliases:[`Q#`,`qsharp`],loader:()=>l(()=>import(`./qsharp-DkqhCAOL.js`),[])}),N({id:`r`,extensions:[`.r`,`.rhistory`,`.rmd`,`.rprofile`,`.rt`],aliases:[`R`,`r`],loader:()=>l(()=>import(`./r-BwWrilGY.js`),[])}),N({id:`razor`,extensions:[`.cshtml`],aliases:[`Razor`,`razor`],mimetypes:[`text/x-cshtml`],loader:()=>l(()=>import(`./razor-8dcufk_L.js`),__vite__mapDeps([10,1,2]))}),N({id:`redis`,extensions:[`.redis`],aliases:[`redis`],loader:()=>l(()=>import(`./redis-ClamHrr6.js`),[])}),N({id:`redshift`,extensions:[],aliases:[`Redshift`,`redshift`],loader:()=>l(()=>import(`./redshift-DT7zqm-g.js`),[])}),N({id:`restructuredtext`,extensions:[`.rst`],aliases:[`reStructuredText`,`restructuredtext`],loader:()=>l(()=>import(`./restructuredtext-BYgofb2h.js`),[])}),N({id:`ruby`,extensions:[`.rb`,`.rbx`,`.rjs`,`.gemspec`,`.pp`],filenames:[`rakefile`,`Gemfile`],aliases:[`Ruby`,`rb`],loader:()=>l(()=>import(`./ruby-DezsRK8O.js`),[])}),N({id:`rust`,extensions:[`.rs`,`.rlib`],aliases:[`Rust`,`rust`],loader:()=>l(()=>import(`./rust-DdL9SqIa.js`),[])}),N({id:`sb`,extensions:[`.sb`],aliases:[`Small Basic`,`sb`],loader:()=>l(()=>import(`./sb-CcwsVR0C.js`),[])}),N({id:`scala`,extensions:[`.scala`,`.sc`,`.sbt`],aliases:[`Scala`,`scala`,`SBT`,`Sbt`,`sbt`,`Dotty`,`dotty`],mimetypes:[`text/x-scala-source`,`text/x-scala`,`text/x-sbt`,`text/x-dotty`],loader:()=>l(()=>import(`./scala-DHpiXF5c.js`),[])}),N({id:`scheme`,extensions:[`.scm`,`.ss`,`.sch`,`.rkt`],aliases:[`scheme`,`Scheme`],loader:()=>l(()=>import(`./scheme-BeGwcela.js`),[])}),N({id:`scss`,extensions:[`.scss`],aliases:[`Sass`,`sass`,`scss`],mimetypes:[`text/x-scss`,`text/scss`],loader:()=>l(()=>import(`./scss-gp-XZpBa.js`),[])}),N({id:`shell`,extensions:[`.sh`,`.bash`],aliases:[`Shell`,`sh`],loader:()=>l(()=>import(`./shell-CC2rA5mh.js`),[])}),N({id:`sol`,extensions:[`.sol`],aliases:[`sol`,`solidity`,`Solidity`],loader:()=>l(()=>import(`./solidity-BEEn4gHE.js`),[])}),N({id:`aes`,extensions:[`.aes`],aliases:[`aes`,`sophia`,`Sophia`],loader:()=>l(()=>import(`./sophia-CRfGWb83.js`),[])}),N({id:`sparql`,extensions:[`.rq`],aliases:[`sparql`,`SPARQL`],loader:()=>l(()=>import(`./sparql-D_Lu-MrJ.js`),[])}),N({id:`sql`,extensions:[`.sql`],aliases:[`SQL`],loader:()=>l(()=>import(`./sql-NEE52Syq.js`),[])}),N({id:`st`,extensions:[`.st`,`.iecst`,`.iecplc`,`.lc3lib`,`.TcPOU`,`.TcDUT`,`.TcGVL`,`.TcIO`],aliases:[`StructuredText`,`scl`,`stl`],loader:()=>l(()=>import(`./st-DbInun42.js`),[])}),N({id:`swift`,aliases:[`Swift`,`swift`],extensions:[`.swift`],mimetypes:[`text/swift`],loader:()=>l(()=>import(`./swift-Bxkupp3x.js`),[])}),N({id:`systemverilog`,extensions:[`.sv`,`.svh`],aliases:[`SV`,`sv`,`SystemVerilog`,`systemverilog`],loader:()=>l(()=>import(`./systemverilog-Bz4Y3fRF.js`),[])}),N({id:`verilog`,extensions:[`.v`,`.vh`],aliases:[`V`,`v`,`Verilog`,`verilog`],loader:()=>l(()=>import(`./systemverilog-Bz4Y3fRF.js`),[])}),N({id:`tcl`,extensions:[`.tcl`],aliases:[`tcl`,`Tcl`,`tcltk`,`TclTk`,`tcl/tk`,`Tcl/Tk`],loader:()=>l(()=>import(`./tcl-DISqw1ZD.js`),[])}),N({id:`twig`,extensions:[`.twig`],aliases:[`Twig`,`twig`],mimetypes:[`text/x-twig`],loader:()=>l(()=>import(`./twig-De2hgUGE.js`),[])}),N({id:`typescript`,extensions:[`.ts`,`.tsx`,`.cts`,`.mts`],aliases:[`TypeScript`,`ts`,`typescript`],mimetypes:[`text/typescript`],loader:()=>l(()=>import(`./typescript-BmMKbpGz.js`),__vite__mapDeps([11,6,1,2]))}),N({id:`typespec`,extensions:[`.tsp`],aliases:[`TypeSpec`],loader:()=>l(()=>import(`./typespec-BDlM0cWx.js`),[])}),N({id:`vb`,extensions:[`.vb`],aliases:[`Visual Basic`,`vb`],loader:()=>l(()=>import(`./vb-DV3o63ZY.js`),[])}),N({id:`wgsl`,extensions:[`.wgsl`],aliases:[`WebGPU Shading Language`,`WGSL`,`wgsl`],loader:()=>l(()=>import(`./wgsl-DpFanUEy.js`),[])}),N({id:`xml`,extensions:[`.xml`,`.xsd`,`.dtd`,`.ascx`,`.csproj`,`.config`,`.props`,`.targets`,`.wxi`,`.wxl`,`.wxs`,`.xaml`,`.svg`,`.svgz`,`.opf`,`.xslt`,`.xsl`],firstLine:`(\\<\\?xml.*)|(\\<svg)|(\\<\\!doctype\\s+svg)`,aliases:[`XML`,`xml`],mimetypes:[`text/xml`,`application/xml`,`application/xaml+xml`,`application/xml-dtd`],loader:()=>l(()=>import(`./xml-pt25-HDV.js`),__vite__mapDeps([12,1,2]))}),N({id:`yaml`,extensions:[`.yaml`,`.yml`],aliases:[`YAML`,`yaml`,`YML`,`yml`],mimetypes:[`application/x-yaml`,`text/x-yaml`],loader:()=>l(()=>import(`./yaml-BI_CPO5a.js`),__vite__mapDeps([13,1,2]))});var v1=class{constructor(e,t,n){this._onDidChange=new s,this._languageId=e,this.setOptions(t),this.setModeConfiguration(n)}get onDidChange(){return this._onDidChange.event}get languageId(){return this._languageId}get modeConfiguration(){return this._modeConfiguration}get diagnosticsOptions(){return this.options}get options(){return this._options}setOptions(e){this._options=e||Object.create(null),this._onDidChange.fire(this)}setDiagnosticsOptions(e){this.setOptions(e)}setModeConfiguration(e){this._modeConfiguration=e||Object.create(null),this._onDidChange.fire(this)}},y1={validate:!0,lint:{compatibleVendorPrefixes:`ignore`,vendorPrefix:`warning`,duplicateProperties:`warning`,emptyRules:`warning`,importStatement:`ignore`,boxModel:`ignore`,universalSelector:`ignore`,zeroUnits:`ignore`,fontFaceProperties:`warning`,hexColorLength:`error`,argumentsInColorFunction:`error`,unknownProperties:`warning`,ieHack:`ignore`,unknownVendorSpecificProperties:`ignore`,propertyIgnoredDueToDisplay:`warning`,important:`ignore`,float:`ignore`,idSelector:`ignore`},data:{useDefaultDataProvider:!0},format:{newlineBetweenSelectors:!0,newlineBetweenRules:!0,spaceAroundSelectorSeparator:!1,braceStyle:`collapse`,maxPreserveNewLines:void 0,preserveNewLines:!0}},b1={completionItems:!0,hovers:!0,documentSymbols:!0,definitions:!0,references:!0,documentHighlights:!0,rename:!0,colors:!0,foldingRanges:!0,diagnostics:!0,selectionRanges:!0,documentFormattingEdits:!0,documentRangeFormattingEdits:!0},x1=new v1(`css`,y1,b1),S1=new v1(`scss`,y1,b1),C1=new v1(`less`,y1,b1);function w1(){return l(()=>import(`./cssMode-BtQ_v--S.js`),__vite__mapDeps([14,15,1,2,16,17,18]))}o.onLanguage(`less`,()=>{w1().then(e=>e.setupMode(C1))}),o.onLanguage(`scss`,()=>{w1().then(e=>e.setupMode(S1))}),o.onLanguage(`css`,()=>{w1().then(e=>e.setupMode(x1))});var T1=class{constructor(e,t,n){this._onDidChange=new s,this._languageId=e,this.setOptions(t),this.setModeConfiguration(n)}get onDidChange(){return this._onDidChange.event}get languageId(){return this._languageId}get options(){return this._options}get modeConfiguration(){return this._modeConfiguration}setOptions(e){this._options=e||Object.create(null),this._onDidChange.fire(this)}setModeConfiguration(e){this._modeConfiguration=e||Object.create(null),this._onDidChange.fire(this)}},E1={format:{tabSize:4,insertSpaces:!1,wrapLineLength:120,unformatted:`default": "a, abbr, acronym, b, bdo, big, br, button, cite, code, dfn, em, i, img, input, kbd, label, map, object, q, samp, select, small, span, strong, sub, sup, textarea, tt, var`,contentUnformatted:`pre`,indentInnerHtml:!1,preserveNewLines:!0,maxPreserveNewLines:void 0,indentHandlebars:!1,endWithNewline:!1,extraLiners:`head, body, /html`,wrapAttributes:`auto`},suggest:{},data:{useDefaultDataProvider:!0}};function e0(e){return{completionItems:!0,hovers:!0,documentSymbols:!0,links:!0,documentHighlights:!0,rename:!0,colors:!0,foldingRanges:!0,selectionRanges:!0,diagnostics:e===t0,documentFormattingEdits:e===t0,documentRangeFormattingEdits:e===t0}}var t0=`html`,n0=`handlebars`,r0=`razor`;i0(t0,E1,e0(t0)).defaults,i0(n0,E1,e0(n0)).defaults,i0(r0,E1,e0(r0)).defaults;function i0(e,t=E1,n=e0(e)){let r=new T1(e,t,n),i,a=o.onLanguage(e,async()=>{i=(await l(()=>import(`./htmlMode-DZJuvCqc.js`),__vite__mapDeps([19,15,1,2,16,17,18]))).setupMode(r)});return{defaults:r,dispose(){a.dispose(),i?.dispose(),i=void 0}}}var a0=new class{constructor(e,t,n){this._onDidChange=new s,this._languageId=e,this.setDiagnosticsOptions(t),this.setModeConfiguration(n)}get onDidChange(){return this._onDidChange.event}get languageId(){return this._languageId}get modeConfiguration(){return this._modeConfiguration}get diagnosticsOptions(){return this._diagnosticsOptions}setDiagnosticsOptions(e){this._diagnosticsOptions=e||Object.create(null),this._onDidChange.fire(this)}setModeConfiguration(e){this._modeConfiguration=e||Object.create(null),this._onDidChange.fire(this)}}(`json`,{validate:!0,allowComments:!0,schemas:[],enableSchemaRequest:!1,schemaRequest:`warning`,schemaValidation:`warning`,comments:`error`,trailingCommas:`error`},{documentFormattingEdits:!0,documentRangeFormattingEdits:!0,completionItems:!0,hovers:!0,documentSymbols:!0,tokens:!0,colors:!0,foldingRanges:!0,diagnostics:!0,selectionRanges:!0});o.register({id:`json`,extensions:[`.json`,`.bowerrc`,`.jshintrc`,`.jscsrc`,`.eslintrc`,`.babelrc`,`.har`],aliases:[`JSON`,`json`],mimetypes:[`application/json`]}),o.onLanguage(`json`,()=>{l(()=>import(`./jsonMode-6iBB6DJ-.js`),__vite__mapDeps([20,15,1,2,16,17,18])).then(e=>e.setupMode(a0))});var o0=`__monacoFindWidgetTabIndexPatchApplied`,s0=`__monacoFindWidgetOriginalTabIndex`;function c0(e,t){let n=e?._domNode;if(!n)return;let r=n.querySelectorAll(`input, textarea, [tabindex], [role="button"], [role="checkbox"]`);for(let e of r)if(e instanceof HTMLElement){if(t){if(!(s0 in e.dataset))continue;let t=e.dataset[s0];t===``?e.removeAttribute(`tabindex`):e.tabIndex=Number(t),delete e.dataset[s0]}else s0 in e.dataset||(e.dataset[s0]=e.getAttribute(`tabindex`)??``),e.tabIndex=-1}}if(!c[o0]){let e=c.prototype._reveal,t=c.prototype._hide;c.prototype._reveal=function(...t){e.apply(this,t),c0(this,!0)},c.prototype._hide=function(...e){t.apply(this,e),c0(this,!1)},c[o0]=!0}var l0=class{ready;worker;pending=new Map;nextRequestId=1;resolveReady;rejectReady;terminalError;analysisInFlight=!1;queuedAnalysis;constructor(){this.ready=new Promise((e,t)=>{this.resolveReady=e,this.rejectReady=t}),this.worker=new Worker(new URL(`/celox/playground/assets/celox-compiler-worker-DP-2Vh1J.js`,``+import.meta.url),{type:`module`}),this.worker.addEventListener(`message`,e=>{this.handleMessage(e.data)}),this.worker.addEventListener(`error`,e=>{this.fail(Error(e.message||`Celox compiler worker failed`))}),this.worker.addEventListener(`messageerror`,()=>{this.fail(Error(`Celox compiler worker sent an invalid message`))})}async genTsFromSource(e){return this.request({type:`genTsFromSource`,sources:e})}genTsFromSourceLatest(e){return new Promise((t,n)=>{let r={resolve:t,reject:n};this.analysisInFlight?this.queuedAnalysis?(this.queuedAnalysis.sources=e,this.queuedAnalysis.waiters.push(r)):this.queuedAnalysis={sources:e,waiters:[r]}:(this.analysisInFlight=!0,this.runAnalysis({sources:e,waiters:[r]}))})}async runTimedTestbench(e,t,n){return this.request({type:`runTimedTestbench`,sources:e,top:t,options:n})}async compile(e,t,n){return this.request({type:`compile`,sources:e,top:t,fourState:n.fourState})}async request(e){if(this.terminalError||(await this.ready,this.terminalError))throw this.terminalError;let t=this.nextRequestId++,n=new Promise((e,n)=>{this.pending.set(t,{resolve:e,reject:n})});return this.worker.postMessage({...e,id:t}),n}async runAnalysis(e){try{let t=await this.genTsFromSource(e.sources);for(let n of e.waiters)n.resolve(t)}catch(t){let n=t instanceof Error?t:Error(String(t));for(let t of e.waiters)t.reject(n)}finally{let e=this.queuedAnalysis;this.queuedAnalysis=void 0,e?this.runAnalysis(e):this.analysisInFlight=!1}}handleMessage(e){if(e.type===`ready`){this.resolveReady();return}if(e.type===`initError`){this.fail(Error(e.error));return}let t=this.pending.get(e.id);t&&(this.pending.delete(e.id),e.type===`result`?t.resolve(e.value):t.reject(Error(e.error)))}fail(e){if(!this.terminalError){this.terminalError=e,this.rejectReady(e);for(let t of this.pending.values())t.reject(e);this.pending.clear()}}};function u0(e){return/\.svh?$/i.test(e)}function d0(e){return e.endsWith(`.veryl`)}function f0(e){return u0(e)||d0(e)}function p0(e){let t=[],n=/(?:^|\s)(?:module|macromodule)\s+([A-Za-z_][\w]*)/gm,r=h0(e),i;for(;(i=n.exec(r))!==null;)t.push(i[1]);return t}function m0(e,t,n){let r=new Set,i=e=>{let t=e.replace(/\\/g,`/`).replace(/^\.\//,``);r.add(t);let n=t.lastIndexOf(`.`);if(n>0){let e=t.slice(n+1);r.add(`${t.slice(0,n)}.d.${e}.ts`)}};n&&i(n);for(let n of t)p0(n.content).includes(e)&&i(n.path);for(let t of[`veryl`,`sv`,`svh`])i(`src/${e}.${t}`);return[...r]}function h0(e){return e.replace(/\/\*[\s\S]*?\*\//g,` `).replace(/\/\/[^\n]*/g,` `)}function g0(e){let t=[],n=0,r=0;for(let i=0;i<e.length;i++){let a=e[i];a===`(`||a===`[`||a===`{`?n++:a===`)`||a===`]`||a===`}`?n--:a===`,`&&n===0&&(t.push(e.slice(r,i)),r=i+1)}return t.push(e.slice(r)),t.map(e=>e.trim()).filter(Boolean)}function _0(e,t){let n=0;for(let r=t;r<e.length;r++)if(e[r]===`(`)n++;else if(e[r]===`)`&&--n===0)return{text:e.slice(t+1,r),end:r};return null}function v0(e){if(!e)return 1;let t=e.match(/^\[\s*(-?\d+)\s*:\s*(-?\d+)\s*\]$/);return t?Math.abs(Number(t[1])-Number(t[2]))+1:1}function y0(e){return e===`string`?`string`:e===`bit`||e===`int`?`bit`:`logic`}function b0(e,t){let n=e.trim();if(!n)return null;let r=n.indexOf(`=`);r>=0&&(n=n.slice(0,r).trim());let i=t?{...t}:{direction:`input`,kind:`logic`,width:1},a=n.match(/^(input|output|inout|ref)\b\s*/);a&&(i.direction=a[1],n=n.slice(a[0].length)),n=n.replace(/^(?:wire|tri|uwire|var)\b\s*/,``);let o=n.match(/^(logic|reg|bit|integer|int|time|string)\b\s*(?:signed|unsigned)?\s*/);o?(i.kind=y0(o[1]),n=n.slice(o[0].length)):n=n.replace(/^(?:signed|unsigned)\b\s*/,``);let s=n.match(/^(\[[^\]]*\](?:\s*\[[^\]]*\])?)\s*/);s&&(i.width=v0(s[1].trim().split(/\s+/)[0]),n=n.slice(s[0].length));let c=n.match(/^([A-Za-z_][\w]*)/);return c?{name:c[1],shape:i,isArray:/^\s*\[/.test(n.slice(c[0].length))}:null}function x0(e,t){let n=e.kind===`logic`;return{direction:e.direction===`ref`?`inout`:e.direction,kind:e.kind,width:e.width,...t?{isArray:t}:{},is4state:n}}function S0(e){let t={},n=h0(e),r=n.match(/(?:module|macromodule)\s+[A-Za-z_][\w]*/);if(!r||r.index===void 0)return t;let i=r.index+r[0].length,a=n.slice(i).match(/^\s*#\s*\(/);if(a){let e=_0(n,i+a[0].length-1);e&&(i=e.end+1)}let o=n.indexOf(`(`,i);if(o<0)return t;let s=_0(n,o);if(!s)return t;let c=null;for(let e of g0(s.text)){let n=b0(e,c);n&&(c=n.shape,t[n.name]=x0(n.shape,n.isArray))}let l=n.slice(s.end+1),u=/\b(input|output|inout)\s+(?:(?:wire|tri|var)\s+)?(logic|reg|bit|integer|int|time|string)?\s*(?:signed|unsigned)?\s*(\[[^\]]*\])?\s*([^;]+);/g,d;for(;(d=u.exec(l))!==null;)for(let e of g0(d[4])){let n=e.match(/^([A-Za-z_][\w]*)/)?.[1];if(!n)continue;let r=y0(d[2]);t[n]=x0({direction:d[1],kind:r,width:v0(d[3])},/^\s*\[/.test(e.slice(n.length)))}return t}function C0(e,t){let n=e;for(let e of t){let t=n[e];if(t!==void 0)return t}throw Error(`Missing Monaco enum value for ${t.join(` / `)}`)}var w0=[`lib.es2022.d.ts`,`lib.es2020.bigint.d.ts`,`lib.dom.d.ts`,`lib.dom.iterable.d.ts`],T0=`file:///node_modules/@celox-sim/celox`;function E0(e){return e.replace(/from\s+["']\.\/([\w-]+)\.js["']/g,`from "@celox-sim/celox/$1"`)}function ev(e){let t=[];for(let[n,r]of Object.entries(e)){let e=/([\w-]+)\.d\.ts$/.exec(n)?.[1];if(!e)continue;let i=E0(r);t.push({content:i,filePath:`${T0}/dist/${e}.d.ts`}),t.push({content:i,filePath:`${T0}/${e}.d.ts`})}return t}var tv=Symbol.for(`veryl:X`),nv=Symbol.for(`veryl:Z`);function rv(e,t){return{__fourState:!0,value:BigInt(e),mask:BigInt(t)}}var iv=0xffffffff;function av(e,t){if(!Number.isInteger(e)||e<0||e>iv)throw RangeError(`${t} ${e} must be an integer between 0 and ${iv}`)}function ov(e,t){if(av(e,`Event ID`),!t.has(e)){let n=[...t].sort((e,t)=>e-t).join(`, `);throw RangeError(`Unknown event ID ${e}. Available IDs: ${n||`(none)`}`)}}function sv(e,t,n){let r,i,a=!1;if(typeof t==`object`&&t?(r=t.id,i=n??1,a=!0):typeof t==`number`&&n!==void 0?(r=t,i=n,a=!0):(r=e.defaultEventId,i=typeof t==`number`?t:n??1),av(i,`Tick count`),a)ov(r,e.knownEventIds);else if(i>0){if(e.knownEventIds.size===0)throw Error(`Simulator has no events to tick`);ov(r,e.knownEventIds)}e.flushDirty();for(let t=0;t<i;t++)e.tickOne(r)}function cv(e,t){let n=new Uint8Array(e.buffer);for(let[e,r]of t)n.fill(255,e,e+r*2)}function lv(e,t,n,r){let i=n===tv,a=n===nv,o=typeof n==`object`&&!!n&&n.__fourState===!0;if((i||a||o)&&(!r||!t.is_4state))throw Error(`Cannot assign a 4-state value in 2-state mode`);let s=(1n<<BigInt(t.width))-1n,c,l;i?l=c=s:a?(c=0n,l=s):o?(c=n.value&s,l=n.mask&s):(c=BigInt(n)&s,l=0n);for(let n=0;n<t.byte_size;n++)e.setUint8(t.offset+n,Number(c&255n)),c>>=8n;if(t.is_4state)for(let n=0;n<t.byte_size;n++)e.setUint8(t.offset+t.byte_size+n,Number(l&255n)),l>>=8n}function uv(e){return typeof e==`object`&&!!e&&e.__fourState===!0}function dv(e,t,n){if(n<=8){let r=e.getUint8(t);return n===8?r:r&(1<<n)-1}if(n<=16){let r=e.getUint16(t,!0);return n===16?r:r&(1<<n)-1}if(n<=24){let r=e.getUint16(t,!0)|e.getUint8(t+2)<<16;return n===24?r:(r&(1<<n)-1)>>>0}if(n<=32){let r=e.getUint32(t,!0);return n===32?r:(r&(1<<n)-1)>>>0}let r=e.getUint32(t,!0),i;return i=n<=40?e.getUint8(t+4):n<=48?e.getUint16(t+4,!0):e.getUint16(t+4,!0)|e.getUint8(t+6)<<16,r+(i&(1<<n-32)-1)*4294967296}function fv(e,t,n,r){if(n<=8)e.setUint8(t,r&(1<<n)-1);else if(n<=16)e.setUint16(t,r&(1<<n)-1,!0);else if(n<=24){let i=(r&(1<<n)-1)>>>0;e.setUint16(t,i&65535,!0),e.setUint8(t+2,i>>>16&255)}else if(n<=32)e.setUint32(t,r>>>0,!0);else{let i=Math.floor(r/4294967296)&(1<<n-32)-1;e.setUint32(t,r>>>0,!0),n<=40?e.setUint8(t+4,i&255):n<=48?e.setUint16(t+4,i&65535,!0):(e.setUint16(t+4,i&65535,!0),e.setUint8(t+6,i>>>16&255))}}function pv(e,t,n){let r=0n,i=Math.floor(n/8);for(let n=0;n<i;n++){let i=e.getBigUint64(t+n*8,!0);r|=i<<BigInt(n*64)}let a=n%8;if(a>0){let n=t+i*8;for(let t=0;t<a;t++)r|=BigInt(e.getUint8(n+t))<<BigInt(i*64+t*8)}return r}function mv(e,t,n,r){let i=Math.floor(n/8);for(let n=0;n<i;n++)e.setBigUint64(t+n*8,r&18446744073709551615n,!0),r>>=64n;let a=n%8;if(a>0){let n=t+i*8;for(let t=0;t<a;t++)e.setUint8(n+t,Number(r&255n)),r>>=8n}}function hv(e,t,n){let r=BigInt.asUintN(t.width,typeof n==`bigint`?n:BigInt(n));t.width<=53?fv(e,t.offset,t.width,Number(r)):mv(e,t.offset,t.byteSize,r)}function gv(e,t,n,r,i,a){let o=new DataView(e),s=Object.create(null);for(let[e,a]of Object.entries(n)){if(a.type===`clock`)continue;if(a.interface){let n=xv(o,t,a.interface,e,r,i);Object.defineProperty(s,e,{value:n,enumerable:!0,configurable:!1,writable:!1});continue}let n=t[e];if(n){if(a.arrayDims&&a.arrayDims.length>0){let t=ey(o,n,a,r,i);Object.defineProperty(s,e,{value:t,enumerable:!0,configurable:!1,writable:!1})}else bv(s,e,o,n,a,r,i)}}if(a){for(let[t,n]of Object.entries(a.children))if(n.length===1&&!n[0].indexed&&(n[0].index??0)===0){let a=_v(e,n[0],r,i);Object.defineProperty(s,t,{value:a,enumerable:!0,configurable:!1,writable:!1})}else if(n.length>0){let a=[];n.forEach((t,n)=>{a[t.index??n]=_v(e,t,r,i)}),Object.defineProperty(s,t,{value:a,enumerable:!0,configurable:!1,writable:!1})}}return s}function _v(e,t,n,r){let i=new DataView(e),a=Object.create(null);for(let[e,o]of Object.entries(t.ports)){if(o.type===`clock`)continue;if(o.interface){let s=xv(i,t.forDut,o.interface,e,n,r);Object.defineProperty(a,e,{value:s,enumerable:!0,configurable:!1,writable:!1});continue}let s=t.forDut[e];if(s){if(o.arrayDims&&o.arrayDims.length>0){let t=ey(i,s,o,n,r);Object.defineProperty(a,e,{value:t,enumerable:!0,configurable:!1,writable:!1})}else bv(a,e,i,s,o,n,r)}}for(let[i,o]of Object.entries(t.children))if(o.length===1&&!o[0].indexed&&(o[0].index??0)===0){let t=_v(e,o[0],n,r);Object.defineProperty(a,i,{value:t,enumerable:!0,configurable:!1,writable:!1})}else if(o.length>0){let t=[];o.forEach((i,a)=>{t[i.index??a]=_v(e,i,n,r)}),Object.defineProperty(a,i,{value:t,enumerable:!0,configurable:!1,writable:!1})}return a}function vv(e,t){if(!e.decodeString)throw Error(`String signals require string support in the addon`);return e.decodeString(Number(t))}function yv(e,t){if(typeof t!=`string`)throw TypeError(`Expected a SystemVerilog string value`);if(!e.encodeString)throw Error(`String signals require string support in the addon`);return BigInt(e.encodeString(t))}function bv(e,t,n,r,i,a,o){let s=i?.direction===`output`,c=i?.direction===`input`,l=()=>{if(o.disposed)throw Error(`Simulator has been disposed`);return o.dirty&&!c&&(a.evalComb(),o.dirty=!1),function(e,t){return t.width<=53?BigInt(dv(e,t.offset,t.width)):BigInt.asUintN(t.width,pv(e,t.offset,t.byteSize))}(n,r)},u=()=>{if(o.disposed)throw Error(`Simulator has been disposed`);if(s)throw Error(`Cannot write to output port '${t}'`)};r.typeKind===`string`?Object.defineProperty(e,t,{get:()=>vv(a,l()),set(e){u(),hv(n,r,yv(a,e)),o.dirty=!0,o.written=!0},enumerable:!0}):Object.defineProperty(e,t,{get:l,set(e){if(u(),e===Symbol.for(`veryl:X`)){if(!r.is4state)throw Error(`Port '${t}' is not 4-state; cannot assign X`);(function(e,t){let n=(1n<<BigInt(t.width))-1n;hv(e,t,n),hv(e,{offset:t.offset+t.byteSize,width:t.width,byteSize:t.byteSize,is4state:!1,direction:t.direction},n)})(n,r)}else if(e===Symbol.for(`veryl:Z`)){if(!r.is4state)throw Error(`Port '${t}' is not 4-state; cannot assign Z`);(function(e,t){hv(e,t,0n);let n=(1n<<BigInt(t.width))-1n;hv(e,{offset:t.offset+t.byteSize,width:t.width,byteSize:t.byteSize,is4state:!1,direction:t.direction},n)})(n,r)}else if(uv(e)){if(!r.is4state)throw Error(`Port '${t}' is not 4-state; cannot assign FourState`);(function(e,t,n){hv(e,t,n.value),hv(e,{offset:t.offset+t.byteSize,width:t.width,byteSize:t.byteSize,is4state:!1,direction:t.direction},n.mask)})(n,r,e)}else hv(n,r,typeof e==`bigint`?e:BigInt(e)),r.is4state&&hv(n,{offset:r.offset+r.byteSize,width:r.width,byteSize:r.byteSize,is4state:!1,direction:r.direction},0n);o.dirty=!0,o.written=!0},enumerable:!0,configurable:!1})}function xv(e,t,n,r,i,a){let o=Object.create(null);for(let[s,c]of Object.entries(n)){let n=`${r}.${s}`,l=t[n];if(l){if(c.interface){let r=xv(e,t,c.interface,n,i,a);Object.defineProperty(o,s,{value:r,enumerable:!0,configurable:!1,writable:!1})}else if(c.arrayDims&&c.arrayDims.length>0){let t=ey(e,l,c,i,a);Object.defineProperty(o,s,{value:t,enumerable:!0,configurable:!1,writable:!1})}else bv(o,s,e,l,c,i,a)}}return o}function Sv(e,t,n,r,i){let a=r*n,o=t+(a>>3),s=a&7,c=(1<<n)-1,l=i&c,u=e.getUint8(o);if(e.setUint8(o,u&~(c<<s&255)|l<<s&255),s+n>8){let t=8-s,n=e.getUint8(o+1),r=c>>t;e.setUint8(o+1,n&~r|l>>t)}}function Cv(e,t,n,r){let i=r*n,a=t+(i>>3),o=i&7,s=o+n+7>>3,c=0n;for(let t=0;t<s;t++)c|=BigInt(e.getUint8(a+t))<<BigInt(t*8);return(c>>=BigInt(o))&(1n<<BigInt(n))-1n}function wv(e,t,n,r,i){let a=r*n,o=t+(a>>3),s=a&7,c=s+n+7>>3,l=0n;for(let t=0;t<c;t++)l|=BigInt(e.getUint8(o+t))<<BigInt(t*8);let u=(1n<<BigInt(n))-1n,d=u<<BigInt(s);l=l&~d|(i&u)<<BigInt(s);for(let t=0;t<c;t++)e.setUint8(o+t,Number(l>>BigInt(t*8)&255n))}function Tv(e,t,n,r){let i=t.offset,a=(1n<<BigInt(n))-1n;if(t.arrayElementStride!==void 0&&t.arrayPlaneSize!==void 0){let r=t.arrayElementStride,o=Math.ceil(n/8),s=t.arrayPlaneSize,c=(e,t)=>i+(t?s:0)+e*r;return{read(t,n){return pv(e,c(t,n),o)&a},write(t,n,r){mv(e,c(t,n),o,r&a)}}}let o=Math.ceil(r*n/8),s=e=>i+(e?o:0);if(n<8)return{read(t,r){return BigInt(function(e,t,n,r){let i=r*n,a=t+(i>>3),o=i&7,s=(1<<n)-1;return o+n<=8?e.getUint8(a)>>o&s:(e.getUint8(a)|e.getUint8(a+1)<<8)>>o&s}(e,s(r),n,t))},write(t,r,i){Sv(e,s(r),n,t,Number(i&a))}};if(n%8!=0)return{read(t,r){return Cv(e,s(r),n,t)},write(t,r,i){wv(e,s(r),n,t,i)}};let c=n/8,l=n===8||n===16||n===32,u=(e,t)=>s(t)+e*c;return{read(t,r){let i=u(t,r);return l?BigInt(dv(e,i,n)):pv(e,i,c)&a},write(t,r,i){let o=u(t,r),s=i&a;l?fv(e,o,n,Number(s)):mv(e,o,c,s)}}}function Ev(e,t){if(!Number.isInteger(e)||e<0||e>=t)throw RangeError(`Array index ${e} is out of bounds for length ${t}`)}function ey(e,t,n,r,i){let a=n.arrayDims,o=n.width,s=a.reduce((e,t)=>e*t,1),c=n.direction===`output`,l=n.direction===`input`,u=t.is4state,d=(1n<<BigInt(o))-1n,f=Tv(e,t,o,s),p=e=>{if(i.disposed)throw Error(`Simulator has been disposed`);return Ev(e,s),i.dirty&&!l&&(r.evalComb(),i.dirty=!1),f.read(e,!1)},m=e=>{if(i.disposed)throw Error(`Simulator has been disposed`);if(Ev(e,s),c)throw Error(`Cannot write to output array port`)};return t.typeKind===`string`?{length:s,at:e=>vv(r,p(e)),set(e,t){m(e),f.write(e,!1,yv(r,t)),i.dirty=!0,i.written=!0}}:{length:s,at:p,set(e,t){if(m(e),t===Symbol.for(`veryl:X`)){if(!u)throw Error(`Array port is not 4-state; cannot assign X`);f.write(e,!1,d),f.write(e,!0,d)}else if(t===Symbol.for(`veryl:Z`)){if(!u)throw Error(`Array port is not 4-state; cannot assign Z`);f.write(e,!1,0n),f.write(e,!0,d)}else if(uv(t)){if(!u)throw Error(`Array port is not 4-state; cannot assign FourState`);f.write(e,!1,t.value),f.write(e,!0,t.mask)}else{let n=typeof t==`bigint`?t:BigInt(t);f.write(e,!1,n),u&&f.write(e,!0,0n)}i.dirty=!0,i.written=!0}}}function ty(e,t){let n=new Map;return r=>{if(n.has(r))return n.get(r);let i=e(r),a;if(i){let e=t(r,`evalOnly`),n=t(r,`apply`);a=e&&n?{evalApply:i,evalOnly:e,apply:n}:{evalApply:i}}return n.set(r,a),a}}var ny=2;function ry(e,t,n){let r=(t&n&ny)!==0;switch(e){case`posedge`:return t!==1&&n!==0&&!r;case`negedge`:return t!==0&&n!==1&&!r;default:return t!==n}}var iy=class{memory;plans;eventNames;kernels;evalComb;constructor(e,t,n,r,i){this.memory=e,this.plans=t,this.eventNames=new Map(Object.entries(n).map(([e,t])=>[t,e])),this.kernels=r,this.evalComb=i}hasDerived(e){let t=this.plan(e);return!!t&&(t.domains.length>0||t.gated.length>0)}activeEdgeIsRising(e){return this.plan(e)?.edge!==`negedge`}tick(e){let t=this.name(e),n=this.plan(e);if(!n){this.evalComb(),this.kernels(t)?.evalApply(),this.evalComb();return}let r=n.edge!==`negedge`,i=this.edges([e],[r]);(i=this.edges([e],[!r],!i))||this.evalComb()}edges(e,t,n=!0){let r=[],i=[],a=[],o=[],s=!1,c=!1;if(e.forEach((e,n)=>{let l=this.name(e),u=this.plan(e);if(!u)return;let d=+!!t[n],f=this.level(u.signal);if(f===d||i.some(e=>e.signal.offset===u.signal.offset))return;s=!0,c||=u.combRead,this.setLevel(u.signal,d);let p={signal:u.signal,from:f,to:d};if((u.edge===`any`||u.edge===`posedge`==(d===1))&&r.push(l),u.gated.length>0){i.push(p);for(let e of u.gated)o.some(([t])=>t.event===e.event)||o.push([e,i.length-1])}for(let e of u.domains)a.some(t=>t.event===e.event)||a.push(e)}),!s)return!n;let l=e=>!r.includes(e.event);return this.run(r,a.filter(l),o.filter(([e])=>l(e)),i,{settle:n||c,persist:!0})||!n&&!c}run(e,t,n,r,i){let a=t.map(e=>({domain:e,was:this.level(e.signal),fired:!1}));if(n.length===0)return e.length!==0&&(this.fire(e,i.settle),this.evalComb(),this.rounds(a),!0);let o=i.persist?[]:r.map(e=>this.saveLevel(e.signal)),s=!1;for(let e of r)this.level(e.signal)!==e.from&&(this.setLevel(e.signal,e.from),s=!0);(s||i.settle)&&this.evalComb();let c=n.map(([e])=>this.level(e.signal));for(let e of r)this.setLevel(e.signal,e.to);this.evalComb();let l=n.map(([e],t)=>{let n=this.level(e.signal);return{domain:e,was:n,fired:ry(e.edge,c[t]??n,n)}});return this.fire([...e,...l.filter(e=>e.fired).map(e=>e.domain.event)],!1),this.evalComb(),this.rounds([...a,...l]),i.persist||(r.forEach((e,t)=>{this.restoreLevel(e.signal,o[t]??[0,0])}),this.evalComb()),!0}rounds(e){for(;;){let t=e.filter(e=>!e.fired&&ry(e.domain.edge,e.was,this.level(e.domain.signal)));if(t.length===0)return;this.fire(t.map(e=>e.domain.event),!1);for(let e of t)e.fired=!0;this.evalComb()}}fire(e,t){t&&this.evalComb();let n=e.map(e=>this.kernels(e)).filter(e=>e!==void 0),[r]=n;if(n.length===1&&r!==void 0)r.evalApply();else{for(let e of n)e.evalOnly?e.evalOnly():e.evalApply();for(let e of n)e.apply?.()}}bytes(){return new Uint8Array(this.memory.buffer)}byte(e){return this.bytes()[e]??0}fourState(e){return e.fourState??this.plans.fourState}level(e){let t=this.byte(e.offset)&1;return this.fourState(e)&&this.byte(e.offset+1)&1?ny|t:t}setLevel(e,t){let n=this.bytes();if(n[e.offset]=this.byte(e.offset)&-2|t&1,this.fourState(e)){let r=(t&ny)===0?0:1;n[e.offset+1]=this.byte(e.offset+1)&-2|r}}saveLevel(e){return[this.byte(e.offset),this.fourState(e)?this.byte(e.offset+1):0]}restoreLevel(e,t){let n=this.bytes();n[e.offset]=t[0],this.fourState(e)&&(n[e.offset+1]=t[1])}name(e){let t=this.eventNames.get(e);if(t===void 0)throw RangeError(`Unknown event ID ${e}`);return t}plan(e){return this.plans.events[this.name(e)]}};t(((e,t)=>{t.exports={}}))();function ay(e){let t=JSON.parse(e),n={},r={};for(let[e,i]of Object.entries(t)){let t={offset:i.offset,width:i.width,byteSize:i.byte_size>0?i.byte_size:Math.ceil(i.width/8),is4state:i.is_4state,direction:i.direction,arrayElementStride:i.array_element_stride,arrayPlaneSize:i.array_plane_size},a={...t,typeKind:i.type_kind};i.array_dims&&i.array_dims.length>0&&(a.arrayDims=i.array_dims),i.associated_clock&&(a.associatedClock=i.associated_clock),n[e]=a,r[e]=i.type_kind===`string`?a:t}return{signals:n,forDut:r}}function oy(e,t){let n=Object.create(null);for(let[t,r]of Object.entries(e)){let e=r.typeKind,i;i=e===`clock`?`clock`:e.startsWith(`reset`)?`reset`:e===`bit`||e===`string`?e:`logic`;let a={direction:r.direction,type:i,width:r.width,is4state:r.is4state};r.arrayDims&&r.arrayDims.length>0&&(a.arrayDims=r.arrayDims),n[t]=a}let r=Object.create(null),i=new Map;for(let[e,t]of Object.entries(n)){let n=e.indexOf(`.`);if(n<0){r[e]=t;continue}let a=e.slice(0,n),o=e.slice(n+1);if(!i.has(a)){let e=Object.create(null);i.set(a,e),r[a]={direction:`inout`,type:`logic`,width:0,interface:e}}i.get(a)[o]=t}return r}function sy(e,t,n){if(n!==4n&&n!==5n&&n!==260n&&n!==261n)throw Error(`Unsupported WebAssembly floating-point helper: ${n}`);let r=(n&256n)!=0n,i=new DataView(new ArrayBuffer(8)),a=e=>(i.setBigUint64(0,BigInt.asUintN(64,e),!0),r?i.getFloat64(0,!0):i.getFloat32(0,!0)),o=a(e),s=a(t),c=(n&255n)==4n?o%s:o===1||Math.abs(o)===1&&!Number.isFinite(s)&&!Number.isNaN(s)?1:o**s;return r?(i.setFloat64(0,c,!0),i.getBigInt64(0,!0)):(i.setFloat32(0,c,!0),BigInt(i.getUint32(0,!0)))}function cy(e){return()=>e.exports.run()}function ly(){throw Error(`memory files ($readmemh, $readmemb) are not supported in the Playground`)}var uy=class{heap;layout;events;eventNames;knownEventIds;view;runner;fourState;dirty=!1;comb;constructor(e,t){this.heap=t,this.layout=e.layout,this.events=e.events,this.eventNames=Object.keys(e.events),this.knownEventIds=new Set(Object.values(e.events)),this.fourState=e.fourState;let n=Math.max(1,Math.ceil(e.totalSize/65536)),r=new WebAssembly.Memory({initial:n});cv(r,e.fourStateInitRegions),this.view=new DataView(r.buffer);let i=e=>cy(new WebAssembly.Instance(e,{env:{memory:r,celox_extern_4294967295:sy,celox_extern_4294967294:t?.heapCall.bind(t)??ly}}));this.comb=i(e.combModule);let a=new Map;for(let[t,n]of Object.entries(e.eventModules))a.set(t,i(n));let o=ty(e=>a.get(e),(t,n)=>{let r=e.phaseModules[t];return r?i(r[n]):void 0});this.runner=new iy(r,e.edgePlans,e.events,o,this.comb)}evalComb(){this.comb(),this.dirty=!1}flushDirty(){this.dirty&&this.evalComb()}tickOne(e){this.runner.tick(e),this.dirty=!1}edges(e,t){this.dirty=!this.runner.edges(e,t,this.dirty)}activeIsRising(e){return this.runner.activeEdgeIsRising(e)}resolveEvent(e){let t=this.events[e];if(t===void 0)throw Error(`Unknown event '${e}'. Available: ${this.eventNames.join(`, `)}`);return t}signal(e){let t=this.layout[e];if(!t)throw Error(`Unknown port '${e}'. Available: ${Object.keys(this.layout).join(`, `)}`);return t}read(e,t=0){let n=0n,r=e.offset+t*e.byte_size;for(let t=e.byte_size-1;t>=0;t--)n=n<<8n|BigInt(this.view.getUint8(r+t));return e.width<64&&(n&=(1n<<BigInt(e.width))-1n),n}write(e,t){let n=this.layout[e];if(!n)throw Error(`Signal '${e}' not found`);lv(this.view,n,t,this.fourState),this.dirty=!0}dut(){let{signals:e,forDut:t}=ay(JSON.stringify(this.layout)),n=Object.fromEntries(Object.entries(e).filter(([,e])=>e.typeKind===`string`||e.arrayDims?.length)),r=this.heap,i=gv(this.view.buffer,t,oy(n,this.events),{evalComb:()=>this.evalComb(),encodeString:r?.encodeString.bind(r),decodeString:r?.decodeString.bind(r)},this);return new Proxy(i,{get:(e,t)=>{if(Object.hasOwn(e,t))return e[t];let n=this.layout[t];if(n)return n.direction!==`input`&&this.flushDirty(),this.read(n)},set:(e,t,n)=>Object.hasOwn(e,t)?Reflect.set(e,t,n):(this.write(t,n),!0)})}disposed=!1;dispose(){this.disposed=!0,this.heap?.dispose()}fourStateOf(e){let t=this.signal(e);return t.direction!==`input`&&this.flushDirty(),{__fourState:!0,value:this.read(t),mask:t.is_4state?this.read(t,1):0n}}dump(e,t){this.flushDirty();let n=Object.entries(this.layout);t?.(e,n.map(([e,t])=>({name:e,width:t.width})),n.map(([,e])=>this.read(e)))}};function dy(e,t,n){let r=new uy(e,n),i=r.eventNames.length>0?r.events[r.eventNames[0]]:-1,a={defaultEventId:i,knownEventIds:r.knownEventIds,flushDirty:()=>r.flushDirty(),tickOne:e=>r.tickOne(e)},o=e=>{if(e===void 0){if(r.knownEventIds.size===0)throw Error(`Simulator has no events`);return i}let t=typeof e==`number`?e:e.id;if(!r.knownEventIds.has(t))throw RangeError(`Unknown event ID ${t}`);return t},s={dut:r.dut(),warnings:[],tick(e,t){sv(a,e,t)},edges(e){let t=[],n=[];for(let[r,i]of e){if(i!==`posedge`&&i!==`negedge`)throw RangeError(`Unknown clock edge '${String(i)}'`);t.push(o(r)),n.push(i===`posedge`)}r.edges(t,n)},posedge(e){s.edges([[o(e),`posedge`]])},negedge(e){s.edges([[o(e),`negedge`]])},activeEdge(e){let t=o(e);s.edges([[t,r.activeIsRising(t)?`posedge`:`negedge`]])},inactiveEdge(e){let t=o(e);s.edges([[t,r.activeIsRising(t)?`negedge`:`posedge`]])},event(e){return{name:e,id:r.resolveEvent(e)}},fourState(e){return r.fourStateOf(e)},dump(e){r.dump(e,t)},dispose:()=>r.dispose()};return s}function fy(e,t,n){let r=new uy(e,n),{layout:i}=r,a=[],o=new Map,s=0;function c(e){let t=0,n=a.length;for(;t<n;){let r=t+n>>>1;a[r].time<=e.time?t=r+1:n=r}a.splice(t,0,e)}function l(){let e=a[0];if(!e)return null;let t=e.time,n=[];for(;a.length>0&&a[0].time===t;)n.push(a.shift());s=t,r.edges(n.map(e=>e.eventId),n.map(e=>e.nextVal!==0)),r.flushDirty();for(let e of n)e.clockHalfPeriod!=null&&c({time:s+e.clockHalfPeriod,eventId:e.eventId,nextVal:1-e.nextVal,clockHalfPeriod:e.clockHalfPeriod});return s}let u=r.dut(),d={dut:u,warnings:[],addClock(e,t){let n=r.resolveEvent(e);o.set(e,{period:t.period,eventId:n}),c({time:s+(t.initialDelay??0),eventId:n,nextVal:1,clockHalfPeriod:t.period/2})},schedule(e,t){c({time:t.time,eventId:r.resolveEvent(e),nextVal:t.value})},step:l,time(){return s},nextEventTime(){return a[0]?.time??null},runUntil(e,t){let n=t?.maxSteps,r=0;for(;a.length>0&&a[0].time<=e;)if(l(),r++,n!=null&&r>=n)throw Error(`runUntil: exceeded ${n} steps at time ${s} (target ${e})`);s=e},waitUntil(e,t){let n=t?.maxSteps??1e5,r=0;for(;!e()&&a.length!==0;)if(l(),++r>=n)throw Error(`waitUntil: condition not met after ${n} steps at time ${s}`);return s},waitForCycles(e,t,n){if(!o.has(e))throw Error(`No clock registered for '${e}'. Call addClock() first.`);let a=i[e];if(!a)throw Error(`No layout entry for clock '${e}'.`);let s=()=>r.view.getUint8(a.offset)&1,c=s(),l=t;return d.waitUntil(()=>{let e=s();return c===0&&e!==0&&l--,c=e,l<=0},n)},reset(e,t){let n=r.signal(e).type_kind??``;if(!n.startsWith(`reset`))throw Error(`Port '${e}' is not a reset signal (type_kind: '${n}').`);let i=n===`reset_async_low`||n===`reset_sync_low`,a=i?0n:1n,c=i?1n:0n;if(t?.duration!=null)u[e]=a,d.runUntil(s+t.duration);else{let n=o.keys().next().value;if(n)u[e]=a,d.waitForCycles(n,t?.activeCycles??2);else{let t=r.events[e];t===void 0?u[e]=a:(u[e]=c,r.edges([t],[a===1n]),r.flushDirty())}}u[e]=c},event(e){return{name:e,id:r.resolveEvent(e)}},fourState(e){return r.fourStateOf(e)},dump(e){r.dump(e,t)},dispose:()=>r.dispose()};return d}var py=`#share=`,my=131072,hy=524288,gy=64;function _y(e){return!e||e.length>256||e.startsWith(`/`)||e.startsWith(`\\`)||e.includes(`\0`)||e.includes(`\\`)?!1:e.split(`/`).every(e=>e.length>0&&e!==`.`&&e!==`..`)}function vy(e){let t=``,n=32768;for(let r=0;r<e.length;r+=n){let i=e.subarray(r,r+n);t+=String.fromCharCode(...i)}return btoa(t).replace(/\+/g,`-`).replace(/\//g,`_`).replace(/=+$/,``)}function yy(e){if(!/^[A-Za-z0-9_-]*$/.test(e))return null;let t=e.replace(/-/g,`+`).replace(/_/g,`/`)+`=`.repeat((4-e.length%4)%4);try{let e=atob(t),n=new Uint8Array(e.length);for(let t=0;t<e.length;t++)n[t]=e.charCodeAt(t);return n}catch{return null}}async function by(e){if(typeof CompressionStream!=`function`)return null;try{let t=new CompressionStream(`deflate-raw`),n=t.writable.getWriter(),r=n.write(new Uint8Array(e.buffer,e.byteOffset,e.byteLength)).then(()=>n.close()),i=t.readable.getReader(),a=[],o=0;for(;;){let{done:e,value:t}=await i.read();if(e)break;a.push(t),o+=t.byteLength}await r;let s=new Uint8Array(o),c=0;for(let e of a)s.set(e,c),c+=e.byteLength;return s}catch{return null}}async function xy(e,t){if(typeof DecompressionStream!=`function`)return null;try{let n=new DecompressionStream(`deflate-raw`),r=n.writable.getWriter(),i=r.write(new Uint8Array(e.buffer,e.byteOffset,e.byteLength)).then(()=>r.close()).catch(()=>{}),a=n.readable.getReader(),o=[],s=0;for(;;){let{done:e,value:n}=await a.read();if(e)break;if((s+=n.byteLength)>t)return await a.cancel(),null;o.push(n)}await i;let c=new Uint8Array(s),l=0;for(let e of o)c.set(e,l),l+=e.byteLength;return c}catch{return null}}function Sy(e){if(!e||typeof e!=`object`||Array.isArray(e))return null;let t=e;if(t.v!==1||!t.files||typeof t.files!=`object`||Array.isArray(t.files))return null;let n=Object.entries(t.files);if(n.length===0||n.length>gy)return null;let r={};for(let[e,t]of n){if(!_y(e)||typeof t!=`string`)return null;r[e]=t}let i={v:1,files:r};return typeof t.active==`string`&&Object.hasOwn(r,t.active)&&(i.active=t.active),typeof t.target==`string`&&(i.target=t.target),typeof t.args==`string`&&(i.args=t.args),i}async function Cy(e){let t=Sy(e);if(!t)throw Error(`Invalid playground state for sharing`);let n=new TextEncoder().encode(JSON.stringify(t));if(n.byteLength>hy)throw Error(`Playground workspace is too large to encode in a URL`);let r=await by(n),i=r!==null&&r.byteLength<n.byteLength,a=`${py}${i?`z.`:`u.`}${vy(i?r:n)}`;if(a.length>my)throw Error(`Encoded playground URL exceeds maximum length`);return a}async function wy(e){let t=e.startsWith(`#`)?e:`#${e}`;if(!t.startsWith(`#share=`)||t.length>my)return null;let n=t.slice(7),r=n.slice(0,2);if(r!==`z.`&&r!==`u.`)return null;let i=yy(n.slice(2)),a;if(!i)return null;if(r===`z.`)a=await xy(i,hy);else{if(i.byteLength>hy)return null;a=i}if(!a)return null;try{let e=new TextDecoder(`utf-8`,{fatal:!0}).decode(a);return Sy(JSON.parse(e))}catch{return null}}var Ty=`module Counter (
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
`}};function e2(e){return`sv:${e}`}function t2(e){if(!e.startsWith(`sv:`))return null;let t=e.slice(3).trim();return t.length>0?t:null}function n2(e){let t=new Set,n=[];for(let r of e)if(u0(r.path))for(let e of p0(r.content))t.has(e)||(t.add(e),n.push(e));return n}function r2(e){let t=!0,n=!0,r,i=e.trim().split(/\s+/).filter(Boolean);for(let e=0;e<i.length;e++){let a=i[e];if(a===`--2state`||a===`--two-state`)t=!1;else if(a===`--4state`||a===`--four-state`)t=!0;else if(a===`--no-vcd`)n=!1;else if(a===`--vcd`)n=!0;else if(a===`--max-steps`&&e+1<i.length){let t=Number.parseInt(i[++e],10);Number.isFinite(t)&&t>0&&(r=t)}else if(a.startsWith(`--max-steps=`)){let e=Number.parseInt(a.slice(12),10);Number.isFinite(e)&&e>0&&(r=e)}}return r===void 0?{fourState:t,vcd:n}:{fourState:t,vcd:n,maxSteps:r}}var i2={sv_tb_veryl:{top:`Tb`,files:[{path:`src/Counter.veryl`,content:`module Counter (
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
    timeunit 1ns;
    timeprecision 1ns;

    always_ff @(posedge clk or negedge rst_n) begin
        if (!rst_n) begin
            count <= 8'd0;
        end else if (en) begin
            count <= count + 8'd1;
        end
    end
endmodule
`}]}},P;{let e=P||={};e[e.NONE=0]=`NONE`,e[e._abstract=1]=`_abstract`,e[e._accessor=2]=`_accessor`,e[e._as=3]=`_as`,e[e._assert=4]=`_assert`,e[e._asserts=5]=`_asserts`,e[e._async=6]=`_async`,e[e._await=7]=`_await`,e[e._checks=8]=`_checks`,e[e._constructor=9]=`_constructor`,e[e._declare=10]=`_declare`,e[e._enum=11]=`_enum`,e[e._exports=12]=`_exports`,e[e._from=13]=`_from`,e[e._get=14]=`_get`,e[e._global=15]=`_global`,e[e._implements=16]=`_implements`,e[e._infer=17]=`_infer`,e[e._interface=18]=`_interface`,e[e._is=19]=`_is`,e[e._keyof=20]=`_keyof`,e[e._mixins=21]=`_mixins`,e[e._module=22]=`_module`,e[e._namespace=23]=`_namespace`,e[e._of=24]=`_of`,e[e._opaque=25]=`_opaque`,e[e._out=26]=`_out`,e[e._override=27]=`_override`,e[e._private=28]=`_private`,e[e._protected=29]=`_protected`,e[e._proto=30]=`_proto`,e[e._public=31]=`_public`,e[e._readonly=32]=`_readonly`,e[e._require=33]=`_require`,e[e._satisfies=34]=`_satisfies`,e[e._set=35]=`_set`,e[e._static=36]=`_static`,e[e._symbol=37]=`_symbol`,e[e._type=38]=`_type`,e[e._unique=39]=`_unique`,e[e._using=40]=`_using`}var F;{let e=F||={};e[e.PRECEDENCE_MASK=15]=`PRECEDENCE_MASK`,e[e.IS_KEYWORD=16]=`IS_KEYWORD`,e[e.IS_ASSIGN=32]=`IS_ASSIGN`,e[e.IS_RIGHT_ASSOCIATIVE=64]=`IS_RIGHT_ASSOCIATIVE`,e[e.IS_PREFIX=128]=`IS_PREFIX`,e[e.IS_POSTFIX=256]=`IS_POSTFIX`,e[e.IS_EXPRESSION_START=512]=`IS_EXPRESSION_START`,e[e.num=512]=`num`,e[e.bigint=1536]=`bigint`,e[e.decimal=2560]=`decimal`,e[e.regexp=3584]=`regexp`,e[e.string=4608]=`string`,e[e.name=5632]=`name`,e[e.eof=6144]=`eof`,e[e.bracketL=7680]=`bracketL`,e[e.bracketR=8192]=`bracketR`,e[e.braceL=9728]=`braceL`,e[e.braceBarL=10752]=`braceBarL`,e[e.braceR=11264]=`braceR`,e[e.braceBarR=12288]=`braceBarR`,e[e.parenL=13824]=`parenL`,e[e.parenR=14336]=`parenR`,e[e.comma=15360]=`comma`,e[e.semi=16384]=`semi`,e[e.colon=17408]=`colon`,e[e.doubleColon=18432]=`doubleColon`,e[e.dot=19456]=`dot`,e[e.question=20480]=`question`,e[e.questionDot=21504]=`questionDot`,e[e.arrow=22528]=`arrow`,e[e.template=23552]=`template`,e[e.ellipsis=24576]=`ellipsis`,e[e.backQuote=25600]=`backQuote`,e[e.dollarBraceL=27136]=`dollarBraceL`,e[e.at=27648]=`at`,e[e.hash=29184]=`hash`,e[e.eq=29728]=`eq`,e[e.assign=30752]=`assign`,e[e.preIncDec=32640]=`preIncDec`,e[e.postIncDec=33664]=`postIncDec`,e[e.bang=34432]=`bang`,e[e.tilde=35456]=`tilde`,e[e.pipeline=35841]=`pipeline`,e[e.nullishCoalescing=36866]=`nullishCoalescing`,e[e.logicalOR=37890]=`logicalOR`,e[e.logicalAND=38915]=`logicalAND`,e[e.bitwiseOR=39940]=`bitwiseOR`,e[e.bitwiseXOR=40965]=`bitwiseXOR`,e[e.bitwiseAND=41990]=`bitwiseAND`,e[e.equality=43015]=`equality`,e[e.lessThan=44040]=`lessThan`,e[e.greaterThan=45064]=`greaterThan`,e[e.relationalOrEqual=46088]=`relationalOrEqual`,e[e.bitShiftL=47113]=`bitShiftL`,e[e.bitShiftR=48137]=`bitShiftR`,e[e.plus=49802]=`plus`,e[e.minus=50826]=`minus`,e[e.modulo=51723]=`modulo`,e[e.star=52235]=`star`,e[e.slash=53259]=`slash`,e[e.exponent=54348]=`exponent`,e[e.jsxName=55296]=`jsxName`,e[e.jsxText=56320]=`jsxText`,e[e.jsxEmptyText=57344]=`jsxEmptyText`,e[e.jsxTagStart=58880]=`jsxTagStart`,e[e.jsxTagEnd=59392]=`jsxTagEnd`,e[e.typeParameterStart=60928]=`typeParameterStart`,e[e.nonNullAssertion=61440]=`nonNullAssertion`,e[e._break=62480]=`_break`,e[e._case=63504]=`_case`,e[e._catch=64528]=`_catch`,e[e._continue=65552]=`_continue`,e[e._debugger=66576]=`_debugger`,e[e._default=67600]=`_default`,e[e._do=68624]=`_do`,e[e._else=69648]=`_else`,e[e._finally=70672]=`_finally`,e[e._for=71696]=`_for`,e[e._function=73232]=`_function`,e[e._if=73744]=`_if`,e[e._return=74768]=`_return`,e[e._switch=75792]=`_switch`,e[e._throw=77456]=`_throw`,e[e._try=77840]=`_try`,e[e._var=78864]=`_var`,e[e._let=79888]=`_let`,e[e._const=80912]=`_const`,e[e._while=81936]=`_while`,e[e._with=82960]=`_with`,e[e._new=84496]=`_new`,e[e._this=85520]=`_this`,e[e._super=86544]=`_super`,e[e._class=87568]=`_class`,e[e._extends=88080]=`_extends`,e[e._export=89104]=`_export`,e[e._import=90640]=`_import`,e[e._yield=91664]=`_yield`,e[e._null=92688]=`_null`,e[e._true=93712]=`_true`,e[e._false=94736]=`_false`,e[e._in=95256]=`_in`,e[e._instanceof=96280]=`_instanceof`,e[e._typeof=97936]=`_typeof`,e[e._void=98960]=`_void`,e[e._delete=99984]=`_delete`,e[e._async=100880]=`_async`,e[e._get=101904]=`_get`,e[e._set=102928]=`_set`,e[e._declare=103952]=`_declare`,e[e._readonly=104976]=`_readonly`,e[e._abstract=106e3]=`_abstract`,e[e._static=107024]=`_static`,e[e._public=107536]=`_public`,e[e._private=108560]=`_private`,e[e._protected=109584]=`_protected`,e[e._override=110608]=`_override`,e[e._as=112144]=`_as`,e[e._enum=113168]=`_enum`,e[e._type=114192]=`_type`,e[e._implements=115216]=`_implements`}function a2(e){switch(e){case F.num:return`num`;case F.bigint:return`bigint`;case F.decimal:return`decimal`;case F.regexp:return`regexp`;case F.string:return`string`;case F.name:return`name`;case F.eof:return`eof`;case F.bracketL:return`[`;case F.bracketR:return`]`;case F.braceL:return`{`;case F.braceBarL:return`{|`;case F.braceR:return`}`;case F.braceBarR:return`|}`;case F.parenL:return`(`;case F.parenR:return`)`;case F.comma:return`,`;case F.semi:return`;`;case F.colon:return`:`;case F.doubleColon:return`::`;case F.dot:return`.`;case F.question:return`?`;case F.questionDot:return`?.`;case F.arrow:return`=>`;case F.template:return`template`;case F.ellipsis:return`...`;case F.backQuote:return"`";case F.dollarBraceL:return"${";case F.at:return`@`;case F.hash:return`#`;case F.eq:return`=`;case F.assign:return`_=`;case F.preIncDec:case F.postIncDec:return`++/--`;case F.bang:return`!`;case F.tilde:return`~`;case F.pipeline:return`|>`;case F.nullishCoalescing:return`??`;case F.logicalOR:return`||`;case F.logicalAND:return`&&`;case F.bitwiseOR:return`|`;case F.bitwiseXOR:return`^`;case F.bitwiseAND:return`&`;case F.equality:return`==/!=`;case F.lessThan:return`<`;case F.greaterThan:return`>`;case F.relationalOrEqual:return`<=/>=`;case F.bitShiftL:return`<<`;case F.bitShiftR:return`>>/>>>`;case F.plus:return`+`;case F.minus:return`-`;case F.modulo:return`%`;case F.star:return`*`;case F.slash:return`/`;case F.exponent:return`**`;case F.jsxName:return`jsxName`;case F.jsxText:return`jsxText`;case F.jsxEmptyText:return`jsxEmptyText`;case F.jsxTagStart:return`jsxTagStart`;case F.jsxTagEnd:return`jsxTagEnd`;case F.typeParameterStart:return`typeParameterStart`;case F.nonNullAssertion:return`nonNullAssertion`;case F._break:return`break`;case F._case:return`case`;case F._catch:return`catch`;case F._continue:return`continue`;case F._debugger:return`debugger`;case F._default:return`default`;case F._do:return`do`;case F._else:return`else`;case F._finally:return`finally`;case F._for:return`for`;case F._function:return`function`;case F._if:return`if`;case F._return:return`return`;case F._switch:return`switch`;case F._throw:return`throw`;case F._try:return`try`;case F._var:return`var`;case F._let:return`let`;case F._const:return`const`;case F._while:return`while`;case F._with:return`with`;case F._new:return`new`;case F._this:return`this`;case F._super:return`super`;case F._class:return`class`;case F._extends:return`extends`;case F._export:return`export`;case F._import:return`import`;case F._yield:return`yield`;case F._null:return`null`;case F._true:return`true`;case F._false:return`false`;case F._in:return`in`;case F._instanceof:return`instanceof`;case F._typeof:return`typeof`;case F._void:return`void`;case F._delete:return`delete`;case F._async:return`async`;case F._get:return`get`;case F._set:return`set`;case F._declare:return`declare`;case F._readonly:return`readonly`;case F._abstract:return`abstract`;case F._static:return`static`;case F._public:return`public`;case F._private:return`private`;case F._protected:return`protected`;case F._override:return`override`;case F._as:return`as`;case F._enum:return`enum`;case F._type:return`type`;case F._implements:return`implements`;default:return``}}var o2=class{constructor(e,t,n){this.startTokenIndex=e,this.endTokenIndex=t,this.isFunctionScope=n}},s2=class{constructor(e,t,n,r,i,a,o,s,c,l,u,d,f){this.potentialArrowAt=e,this.noAnonFunctionType=t,this.inDisallowConditionalTypesContext=n,this.tokensLength=r,this.scopesLength=i,this.pos=a,this.type=o,this.contextualKeyword=s,this.start=c,this.end=l,this.isType=u,this.scopeDepth=d,this.error=f}},c2=class e{constructor(){e.prototype.__init.call(this),e.prototype.__init2.call(this),e.prototype.__init3.call(this),e.prototype.__init4.call(this),e.prototype.__init5.call(this),e.prototype.__init6.call(this),e.prototype.__init7.call(this),e.prototype.__init8.call(this),e.prototype.__init9.call(this),e.prototype.__init10.call(this),e.prototype.__init11.call(this),e.prototype.__init12.call(this),e.prototype.__init13.call(this)}__init(){this.potentialArrowAt=-1}__init2(){this.noAnonFunctionType=!1}__init3(){this.inDisallowConditionalTypesContext=!1}__init4(){this.tokens=[]}__init5(){this.scopes=[]}__init6(){this.pos=0}__init7(){this.type=F.eof}__init8(){this.contextualKeyword=P.NONE}__init9(){this.start=0}__init10(){this.end=0}__init11(){this.isType=!1}__init12(){this.scopeDepth=0}__init13(){this.error=null}snapshot(){return new s2(this.potentialArrowAt,this.noAnonFunctionType,this.inDisallowConditionalTypesContext,this.tokens.length,this.scopes.length,this.pos,this.type,this.contextualKeyword,this.start,this.end,this.isType,this.scopeDepth,this.error)}restoreFromSnapshot(e){this.potentialArrowAt=e.potentialArrowAt,this.noAnonFunctionType=e.noAnonFunctionType,this.inDisallowConditionalTypesContext=e.inDisallowConditionalTypesContext,this.tokens.length=e.tokensLength,this.scopes.length=e.scopesLength,this.pos=e.pos,this.type=e.type,this.contextualKeyword=e.contextualKeyword,this.start=e.start,this.end=e.end,this.isType=e.isType,this.scopeDepth=e.scopeDepth,this.error=e.error}},I;{let e=I||={};e[e.backSpace=8]=`backSpace`,e[e.lineFeed=10]=`lineFeed`,e[e.tab=9]=`tab`,e[e.carriageReturn=13]=`carriageReturn`,e[e.shiftOut=14]=`shiftOut`,e[e.space=32]=`space`,e[e.exclamationMark=33]=`exclamationMark`,e[e.quotationMark=34]=`quotationMark`,e[e.numberSign=35]=`numberSign`,e[e.dollarSign=36]=`dollarSign`,e[e.percentSign=37]=`percentSign`,e[e.ampersand=38]=`ampersand`,e[e.apostrophe=39]=`apostrophe`,e[e.leftParenthesis=40]=`leftParenthesis`,e[e.rightParenthesis=41]=`rightParenthesis`,e[e.asterisk=42]=`asterisk`,e[e.plusSign=43]=`plusSign`,e[e.comma=44]=`comma`,e[e.dash=45]=`dash`,e[e.dot=46]=`dot`,e[e.slash=47]=`slash`,e[e.digit0=48]=`digit0`,e[e.digit1=49]=`digit1`,e[e.digit2=50]=`digit2`,e[e.digit3=51]=`digit3`,e[e.digit4=52]=`digit4`,e[e.digit5=53]=`digit5`,e[e.digit6=54]=`digit6`,e[e.digit7=55]=`digit7`,e[e.digit8=56]=`digit8`,e[e.digit9=57]=`digit9`,e[e.colon=58]=`colon`,e[e.semicolon=59]=`semicolon`,e[e.lessThan=60]=`lessThan`,e[e.equalsTo=61]=`equalsTo`,e[e.greaterThan=62]=`greaterThan`,e[e.questionMark=63]=`questionMark`,e[e.atSign=64]=`atSign`,e[e.uppercaseA=65]=`uppercaseA`,e[e.uppercaseB=66]=`uppercaseB`,e[e.uppercaseC=67]=`uppercaseC`,e[e.uppercaseD=68]=`uppercaseD`,e[e.uppercaseE=69]=`uppercaseE`,e[e.uppercaseF=70]=`uppercaseF`,e[e.uppercaseG=71]=`uppercaseG`,e[e.uppercaseH=72]=`uppercaseH`,e[e.uppercaseI=73]=`uppercaseI`,e[e.uppercaseJ=74]=`uppercaseJ`,e[e.uppercaseK=75]=`uppercaseK`,e[e.uppercaseL=76]=`uppercaseL`,e[e.uppercaseM=77]=`uppercaseM`,e[e.uppercaseN=78]=`uppercaseN`,e[e.uppercaseO=79]=`uppercaseO`,e[e.uppercaseP=80]=`uppercaseP`,e[e.uppercaseQ=81]=`uppercaseQ`,e[e.uppercaseR=82]=`uppercaseR`,e[e.uppercaseS=83]=`uppercaseS`,e[e.uppercaseT=84]=`uppercaseT`,e[e.uppercaseU=85]=`uppercaseU`,e[e.uppercaseV=86]=`uppercaseV`,e[e.uppercaseW=87]=`uppercaseW`,e[e.uppercaseX=88]=`uppercaseX`,e[e.uppercaseY=89]=`uppercaseY`,e[e.uppercaseZ=90]=`uppercaseZ`,e[e.leftSquareBracket=91]=`leftSquareBracket`,e[e.backslash=92]=`backslash`,e[e.rightSquareBracket=93]=`rightSquareBracket`,e[e.caret=94]=`caret`,e[e.underscore=95]=`underscore`,e[e.graveAccent=96]=`graveAccent`,e[e.lowercaseA=97]=`lowercaseA`,e[e.lowercaseB=98]=`lowercaseB`,e[e.lowercaseC=99]=`lowercaseC`,e[e.lowercaseD=100]=`lowercaseD`,e[e.lowercaseE=101]=`lowercaseE`,e[e.lowercaseF=102]=`lowercaseF`,e[e.lowercaseG=103]=`lowercaseG`,e[e.lowercaseH=104]=`lowercaseH`,e[e.lowercaseI=105]=`lowercaseI`,e[e.lowercaseJ=106]=`lowercaseJ`,e[e.lowercaseK=107]=`lowercaseK`,e[e.lowercaseL=108]=`lowercaseL`,e[e.lowercaseM=109]=`lowercaseM`,e[e.lowercaseN=110]=`lowercaseN`,e[e.lowercaseO=111]=`lowercaseO`,e[e.lowercaseP=112]=`lowercaseP`,e[e.lowercaseQ=113]=`lowercaseQ`,e[e.lowercaseR=114]=`lowercaseR`,e[e.lowercaseS=115]=`lowercaseS`,e[e.lowercaseT=116]=`lowercaseT`,e[e.lowercaseU=117]=`lowercaseU`,e[e.lowercaseV=118]=`lowercaseV`,e[e.lowercaseW=119]=`lowercaseW`,e[e.lowercaseX=120]=`lowercaseX`,e[e.lowercaseY=121]=`lowercaseY`,e[e.lowercaseZ=122]=`lowercaseZ`,e[e.leftCurlyBrace=123]=`leftCurlyBrace`,e[e.verticalBar=124]=`verticalBar`,e[e.rightCurlyBrace=125]=`rightCurlyBrace`,e[e.tilde=126]=`tilde`,e[e.nonBreakingSpace=160]=`nonBreakingSpace`,e[e.oghamSpaceMark=5760]=`oghamSpaceMark`,e[e.lineSeparator=8232]=`lineSeparator`,e[e.paragraphSeparator=8233]=`paragraphSeparator`}var l2,L,R,z,B,u2;function d2(){return u2++}function f2(e){if(`pos`in e){let t=m2(e.pos);e.message+=` (${t.line}:${t.column})`,e.loc=t}return e}var p2=class{constructor(e,t){this.line=e,this.column=t}};function m2(e){let t=1,n=1;for(let r=0;r<e;r++)B.charCodeAt(r)===I.lineFeed?(t++,n=1):n++;return new p2(t,n)}function h2(e,t,n,r){B=e,z=new c2,u2=1,l2=t,L=n,R=r}function V(e){return z.contextualKeyword===e}function g2(e){let t=v4();return t.type===F.name&&t.contextualKeyword===e}function _2(e){return z.contextualKeyword===e&&J(F.name)}function v2(e){_2(e)||U()}function y2(){return Y(F.eof)||Y(F.braceR)||b2()}function b2(){let e=z.tokens[z.tokens.length-1],t=e?e.end:0;for(let e=t;e<z.start;e++){let t=B.charCodeAt(e);if(t===I.lineFeed||t===I.carriageReturn||t===8232||t===8233)return!0}return!1}function x2(){let e=y4();for(let t=z.end;t<e;t++){let e=B.charCodeAt(t);if(e===I.lineFeed||e===I.carriageReturn||e===8232||e===8233)return!0}return!1}function S2(){return J(F.semi)||y2()}function C2(){S2()||U(`Unexpected token, expected ";"`)}function H(e){J(e)||U(`Unexpected token, expected "${a2(e)}"`)}function U(e=`Unexpected token`,t=z.start){if(z.error)return;let n=SyntaxError(e);n.pos=t,z.error=n,z.pos=B.length,X(F.eof)}var w2=[9,11,12,I.space,I.nonBreakingSpace,I.oghamSpaceMark,8192,8193,8194,8195,8196,8197,8198,8199,8200,8201,8202,8239,8287,12288,65279],T2=/(?:\s|\/\/.*|\/\*[^]*?\*\/)*/g,E2=new Uint8Array(65536);for(let e of w2)E2[e]=1;function e4(e){if(e<48)return e===36;if(e<58)return!0;if(e<65)return!1;if(e<91)return!0;if(e<97)return e===95;if(e<123)return!0;if(e<128)return!1;throw Error(`Should not be called with non-ASCII char code.`)}var t4=new Uint8Array(65536);for(let e=0;e<128;e++)t4[e]=+!!e4(e);for(let e=128;e<65536;e++)t4[e]=1;for(let e of w2)t4[e]=0;t4[8232]=0,t4[8233]=0;var n4=t4.slice();for(let e=I.digit0;e<=I.digit9;e++)n4[e]=0;var r4=new Int32Array([-1,27,783,918,1755,2376,2862,3483,-1,3699,-1,4617,4752,4833,5130,5508,5940,-1,6480,6939,7749,8181,8451,8613,-1,8829,-1,-1,-1,54,243,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,432,-1,-1,-1,675,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,81,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,108,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,135,-1,-1,-1,-1,-1,-1,-1,-1,-1,162,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,189,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,216,-1,-1,-1,-1,-1,-1,P._abstract<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,270,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,297,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,324,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,351,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,378,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,405,-1,-1,-1,-1,-1,-1,-1,-1,P._accessor<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._as<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,459,-1,-1,-1,-1,-1,594,-1,-1,-1,-1,-1,-1,486,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,513,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,540,-1,-1,-1,-1,-1,-1,P._assert<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,567,-1,-1,-1,-1,-1,-1,-1,P._asserts<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,621,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,648,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._async<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,702,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,729,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,756,-1,-1,-1,-1,-1,-1,P._await<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,810,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,837,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,864,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,891,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._break<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,945,-1,-1,-1,-1,-1,-1,1107,-1,-1,-1,1242,-1,-1,1350,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,972,1026,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,999,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._case<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1053,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1080,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._catch<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1134,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1161,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1188,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1215,-1,-1,-1,-1,-1,-1,-1,P._checks<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1269,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1296,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1323,-1,-1,-1,-1,-1,-1,-1,(F._class<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1377,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1404,1620,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1431,-1,-1,-1,-1,-1,-1,(F._const<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1458,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1485,-1,-1,-1,-1,-1,-1,-1,-1,1512,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1539,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1566,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1593,-1,-1,-1,-1,-1,-1,-1,-1,P._constructor<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1647,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1674,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1701,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1728,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._continue<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1782,-1,-1,-1,-1,-1,-1,-1,-1,-1,2349,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1809,1971,-1,-1,2106,-1,-1,-1,-1,-1,2241,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1836,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1863,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1890,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1917,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1944,-1,-1,-1,-1,-1,-1,-1,-1,(F._debugger<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,1998,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2025,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2052,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2079,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._declare<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2133,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2160,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2187,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2214,-1,-1,-1,-1,-1,-1,(F._default<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2268,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2295,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2322,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._delete<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._do<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2403,-1,2484,-1,-1,-1,-1,-1,-1,-1,-1,-1,2565,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2430,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2457,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._else<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2511,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2538,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._enum<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2592,-1,-1,-1,2727,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2619,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2646,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2673,-1,-1,-1,-1,-1,-1,(F._export<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2700,-1,-1,-1,-1,-1,-1,-1,P._exports<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2754,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2781,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2808,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2835,-1,-1,-1,-1,-1,-1,-1,(F._extends<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2889,-1,-1,-1,-1,-1,-1,-1,2997,-1,-1,-1,-1,-1,3159,-1,-1,3213,-1,-1,3294,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2916,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2943,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,2970,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._false<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3024,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3051,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3078,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3105,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3132,-1,(F._finally<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3186,-1,-1,-1,-1,-1,-1,-1,-1,(F._for<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3240,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3267,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._from<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3321,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3348,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3375,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3402,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3429,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3456,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._function<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3510,-1,-1,-1,-1,-1,-1,3564,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3537,-1,-1,-1,-1,-1,-1,P._get<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3591,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3618,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3645,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3672,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._global<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3726,-1,-1,-1,-1,-1,-1,3753,4077,-1,-1,-1,-1,4590,-1,-1,-1,-1,-1,-1,-1,(F._if<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3780,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3807,-1,-1,3996,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3834,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3861,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3888,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3915,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3942,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,3969,-1,-1,-1,-1,-1,-1,-1,P._implements<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4023,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4050,-1,-1,-1,-1,-1,-1,(F._import<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._in<<1)+1,-1,-1,-1,-1,-1,4104,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4185,4401,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4131,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4158,-1,-1,-1,-1,-1,-1,-1,-1,P._infer<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4212,-1,-1,-1,-1,-1,-1,-1,4239,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4266,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4293,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4320,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4347,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4374,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._instanceof<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4428,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4455,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4482,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4509,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4536,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4563,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._interface<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._is<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4644,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4671,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4698,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4725,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._keyof<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4779,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4806,-1,-1,-1,-1,-1,-1,(F._let<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4860,-1,-1,-1,-1,-1,4995,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4887,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4914,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4941,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,4968,-1,-1,-1,-1,-1,-1,-1,P._mixins<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5022,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5049,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5076,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5103,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._module<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5157,-1,-1,-1,5373,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5427,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5184,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5211,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5238,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5265,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5292,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5319,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5346,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._namespace<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5400,-1,-1,-1,(F._new<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5454,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5481,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._null<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5535,-1,-1,-1,-1,-1,-1,-1,-1,-1,5562,-1,-1,-1,-1,5697,5751,-1,-1,-1,-1,P._of<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5589,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5616,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5643,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5670,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._opaque<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5724,-1,-1,-1,-1,-1,-1,P._out<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5778,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5805,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5832,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5859,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5886,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5913,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._override<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5967,-1,-1,6345,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,5994,-1,-1,-1,-1,-1,6129,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6021,-1,-1,-1,-1,-1,6048,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6075,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6102,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._private<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6156,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6183,-1,-1,-1,-1,-1,-1,-1,-1,-1,6318,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6210,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6237,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6264,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6291,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._protected<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._proto<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6372,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6399,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6426,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6453,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._public<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6507,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6534,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6696,-1,-1,6831,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6561,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6588,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6615,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6642,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6669,-1,P._readonly<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6723,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6750,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6777,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6804,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._require<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6858,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6885,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6912,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._return<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6966,-1,-1,-1,7182,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7236,7371,-1,7479,-1,7614,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,6993,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7020,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7047,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7074,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7101,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7128,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7155,-1,-1,-1,-1,-1,-1,-1,P._satisfies<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7209,-1,-1,-1,-1,-1,-1,P._set<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7263,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7290,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7317,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7344,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._static<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7398,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7425,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7452,-1,-1,-1,-1,-1,-1,-1,-1,(F._super<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7506,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7533,-1,-1,-1,-1,-1,-1,-1,-1,-1,7560,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7587,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._switch<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7641,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7668,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7695,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7722,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._symbol<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7776,-1,-1,-1,-1,-1,-1,-1,-1,-1,7938,-1,-1,-1,-1,-1,-1,8046,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7803,-1,-1,-1,-1,-1,-1,-1,-1,7857,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7830,-1,-1,-1,-1,-1,-1,-1,(F._this<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7884,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7911,-1,-1,-1,(F._throw<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,7965,-1,-1,-1,8019,-1,-1,-1,-1,-1,-1,7992,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._true<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._try<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8073,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8100,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._type<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8127,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8154,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._typeof<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8208,-1,-1,-1,-1,8343,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8235,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8262,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8289,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8316,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._unique<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8370,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8397,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8424,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,P._using<<1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8478,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8532,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8505,-1,-1,-1,-1,-1,-1,-1,-1,(F._var<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8559,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8586,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._void<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8640,8748,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8667,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8694,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8721,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._while<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8775,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8802,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._with<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8856,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8883,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8910,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,8937,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,(F._yield<<1)+1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1]);function i4(){let e=0,t=0,n=z.pos;for(;n<B.length&&!((t=B.charCodeAt(n))<I.lowercaseA||t>I.lowercaseZ);){let r=r4[e+(t-I.lowercaseA)+1];if(r===-1)break;e=r,n++}let r=r4[e];if(r>-1&&!t4[t])z.pos=n,r&1?X(r>>>1):X(F.name,r>>>1);else{for(;n<B.length;){let e=B.charCodeAt(n);if(t4[e])n++;else if(e===I.backslash){if(n+=2,B.charCodeAt(n)===I.leftCurlyBrace){for(;n<B.length&&B.charCodeAt(n)!==I.rightCurlyBrace;)n++;n++}}else if(e===I.atSign&&B.charCodeAt(n+1)===I.atSign)n+=2;else break}z.pos=n,X(F.name)}}var W;{let e=W||={};e[e.Access=0]=`Access`,e[e.ExportAccess=1]=`ExportAccess`,e[e.TopLevelDeclaration=2]=`TopLevelDeclaration`,e[e.FunctionScopedDeclaration=3]=`FunctionScopedDeclaration`,e[e.BlockScopedDeclaration=4]=`BlockScopedDeclaration`,e[e.ObjectShorthandTopLevelDeclaration=5]=`ObjectShorthandTopLevelDeclaration`,e[e.ObjectShorthandFunctionScopedDeclaration=6]=`ObjectShorthandFunctionScopedDeclaration`,e[e.ObjectShorthandBlockScopedDeclaration=7]=`ObjectShorthandBlockScopedDeclaration`,e[e.ObjectShorthand=8]=`ObjectShorthand`,e[e.ImportDeclaration=9]=`ImportDeclaration`,e[e.ObjectKey=10]=`ObjectKey`,e[e.ImportAccess=11]=`ImportAccess`}var a4;{let e=a4||={};e[e.NoChildren=0]=`NoChildren`,e[e.OneChild=1]=`OneChild`,e[e.StaticChildren=2]=`StaticChildren`,e[e.KeyAfterPropSpread=3]=`KeyAfterPropSpread`}function o4(e){let t=e.identifierRole;return t===W.TopLevelDeclaration||t===W.FunctionScopedDeclaration||t===W.BlockScopedDeclaration||t===W.ObjectShorthandTopLevelDeclaration||t===W.ObjectShorthandFunctionScopedDeclaration||t===W.ObjectShorthandBlockScopedDeclaration}function s4(e){let t=e.identifierRole;return t===W.FunctionScopedDeclaration||t===W.BlockScopedDeclaration||t===W.ObjectShorthandFunctionScopedDeclaration||t===W.ObjectShorthandBlockScopedDeclaration}function c4(e){let t=e.identifierRole;return t===W.TopLevelDeclaration||t===W.ObjectShorthandTopLevelDeclaration||t===W.ImportDeclaration}function l4(e){let t=e.identifierRole;return t===W.TopLevelDeclaration||t===W.BlockScopedDeclaration||t===W.ObjectShorthandTopLevelDeclaration||t===W.ObjectShorthandBlockScopedDeclaration}function u4(e){let t=e.identifierRole;return t===W.FunctionScopedDeclaration||t===W.ObjectShorthandFunctionScopedDeclaration}function d4(e){return e.identifierRole===W.ObjectShorthandTopLevelDeclaration||e.identifierRole===W.ObjectShorthandBlockScopedDeclaration||e.identifierRole===W.ObjectShorthandFunctionScopedDeclaration}var f4=class{constructor(){this.type=z.type,this.contextualKeyword=z.contextualKeyword,this.start=z.start,this.end=z.end,this.scopeDepth=z.scopeDepth,this.isType=z.isType,this.identifierRole=null,this.jsxRole=null,this.shadowsGlobal=!1,this.isAsyncOperation=!1,this.contextId=null,this.rhsEndIndex=null,this.isExpression=!1,this.numNullishCoalesceStarts=0,this.numNullishCoalesceEnds=0,this.isOptionalChainStart=!1,this.isOptionalChainEnd=!1,this.subscriptStartIndex=null,this.nullishStartIndex=null}};function G(){z.tokens.push(new f4),S4()}function p4(){z.tokens.push(new f4),z.start=z.pos,g3()}function m4(){z.type===F.assign&&--z.pos,d3()}function K(e){for(let t=z.tokens.length-e;t<z.tokens.length;t++)z.tokens[t].isType=!0;let t=z.isType;return z.isType=!0,t}function q(e){z.isType=e}function J(e){return Y(e)?(G(),!0):!1}function h4(e){let t=z.isType;z.isType=!0,J(e),z.isType=t}function Y(e){return z.type===e}function g4(){let e=z.snapshot();G();let t=z.type;return z.restoreFromSnapshot(e),t}var _4=class{constructor(e,t){this.type=e,this.contextualKeyword=t}};function v4(){let e=z.snapshot();G();let t=z.type,n=z.contextualKeyword;return z.restoreFromSnapshot(e),new _4(t,n)}function y4(){return b4(z.pos)}function b4(e){return T2.lastIndex=e,e+T2.exec(B)[0].length}function x4(){return B.charCodeAt(y4())}function S4(){if(T4(),z.start=z.pos,z.pos>=B.length){let e=z.tokens;e.length>=2&&e[e.length-1].start>=B.length&&e[e.length-2].start>=B.length&&U(`Unexpectedly reached the end of input.`),X(F.eof)}else{let e=B.charCodeAt(z.pos);n4[e]||e===I.backslash||e===I.atSign&&B.charCodeAt(z.pos+1)===I.atSign?i4():u3(e)}}function C4(){for(;B.charCodeAt(z.pos)!==I.asterisk||B.charCodeAt(z.pos+1)!==I.slash;)if(z.pos++,z.pos>B.length){U(`Unterminated comment`,z.pos-2);return}z.pos+=2}function w4(e){let t=B.charCodeAt(z.pos+=e);if(z.pos<B.length)for(;t!==I.lineFeed&&t!==I.carriageReturn&&t!==I.lineSeparator&&t!==I.paragraphSeparator&&++z.pos<B.length;)t=B.charCodeAt(z.pos)}function T4(){for(;z.pos<B.length;){let e=B.charCodeAt(z.pos);switch(e){case I.carriageReturn:B.charCodeAt(z.pos+1)===I.lineFeed&&++z.pos;case I.lineFeed:case I.lineSeparator:case I.paragraphSeparator:++z.pos;break;case I.slash:switch(B.charCodeAt(z.pos+1)){case I.asterisk:z.pos+=2,C4();break;case I.slash:w4(2);break;default:return}break;default:if(E2[e])++z.pos;else return}}}function X(e,t=P.NONE){z.end=z.pos,z.type=e,z.contextualKeyword=t}function E4(){let e=B.charCodeAt(z.pos+1);e>=I.digit0&&e<=I.digit9?m3(!0):e===I.dot&&B.charCodeAt(z.pos+2)===I.dot?(z.pos+=3,X(F.ellipsis)):(++z.pos,X(F.dot))}function e3(){B.charCodeAt(z.pos+1)===I.equalsTo?Z(F.assign,2):Z(F.slash,1)}function t3(e){let t=e===I.asterisk?F.star:F.modulo,n=1,r=B.charCodeAt(z.pos+1);e===I.asterisk&&r===I.asterisk&&(n++,r=B.charCodeAt(z.pos+2),t=F.exponent),r===I.equalsTo&&B.charCodeAt(z.pos+2)!==I.greaterThan&&(n++,t=F.assign),Z(t,n)}function n3(e){let t=B.charCodeAt(z.pos+1);if(t===e)B.charCodeAt(z.pos+2)===I.equalsTo?Z(F.assign,3):Z(e===I.verticalBar?F.logicalOR:F.logicalAND,2);else{if(e===I.verticalBar){if(t===I.greaterThan){Z(F.pipeline,2);return}if(t===I.rightCurlyBrace&&R){Z(F.braceBarR,2);return}}t===I.equalsTo?Z(F.assign,2):Z(e===I.verticalBar?F.bitwiseOR:F.bitwiseAND,1)}}function r3(){B.charCodeAt(z.pos+1)===I.equalsTo?Z(F.assign,2):Z(F.bitwiseXOR,1)}function i3(e){let t=B.charCodeAt(z.pos+1);t===e?Z(F.preIncDec,2):t===I.equalsTo?Z(F.assign,2):e===I.plusSign?Z(F.plus,1):Z(F.minus,1)}function a3(){let e=B.charCodeAt(z.pos+1);if(e===I.lessThan){if(B.charCodeAt(z.pos+2)===I.equalsTo){Z(F.assign,3);return}z.isType?Z(F.lessThan,1):Z(F.bitShiftL,2)}else e===I.equalsTo?Z(F.relationalOrEqual,2):Z(F.lessThan,1)}function o3(){if(z.isType){Z(F.greaterThan,1);return}let e=B.charCodeAt(z.pos+1);if(e===I.greaterThan){let e=B.charCodeAt(z.pos+2)===I.greaterThan?3:2;if(B.charCodeAt(z.pos+e)===I.equalsTo){Z(F.assign,e+1);return}Z(F.bitShiftR,e)}else e===I.equalsTo?Z(F.relationalOrEqual,2):Z(F.greaterThan,1)}function s3(){z.type===F.greaterThan&&(--z.pos,o3())}function c3(e){let t=B.charCodeAt(z.pos+1);t===I.equalsTo?Z(F.equality,B.charCodeAt(z.pos+2)===I.equalsTo?3:2):e===I.equalsTo&&t===I.greaterThan?(z.pos+=2,X(F.arrow)):Z(e===I.equalsTo?F.eq:F.bang,1)}function l3(){let e=B.charCodeAt(z.pos+1),t=B.charCodeAt(z.pos+2);e===I.questionMark&&!(R&&z.isType)?t===I.equalsTo?Z(F.assign,3):Z(F.nullishCoalescing,2):e===I.dot&&!(t>=I.digit0&&t<=I.digit9)?(z.pos+=2,X(F.questionDot)):(++z.pos,X(F.question))}function u3(e){switch(e){case I.numberSign:++z.pos,X(F.hash);return;case I.dot:E4();return;case I.leftParenthesis:++z.pos,X(F.parenL);return;case I.rightParenthesis:++z.pos,X(F.parenR);return;case I.semicolon:++z.pos,X(F.semi);return;case I.comma:++z.pos,X(F.comma);return;case I.leftSquareBracket:++z.pos,X(F.bracketL);return;case I.rightSquareBracket:++z.pos,X(F.bracketR);return;case I.leftCurlyBrace:R&&B.charCodeAt(z.pos+1)===I.verticalBar?Z(F.braceBarL,2):(++z.pos,X(F.braceL));return;case I.rightCurlyBrace:++z.pos,X(F.braceR);return;case I.colon:B.charCodeAt(z.pos+1)===I.colon?Z(F.doubleColon,2):(++z.pos,X(F.colon));return;case I.questionMark:l3();return;case I.atSign:++z.pos,X(F.at);return;case I.graveAccent:++z.pos,X(F.backQuote);return;case I.digit0:{let e=B.charCodeAt(z.pos+1);if(e===I.lowercaseX||e===I.uppercaseX||e===I.lowercaseO||e===I.uppercaseO||e===I.lowercaseB||e===I.uppercaseB){p3();return}}case I.digit1:case I.digit2:case I.digit3:case I.digit4:case I.digit5:case I.digit6:case I.digit7:case I.digit8:case I.digit9:m3(!1);return;case I.quotationMark:case I.apostrophe:h3(e);return;case I.slash:e3();return;case I.percentSign:case I.asterisk:t3(e);return;case I.verticalBar:case I.ampersand:n3(e);return;case I.caret:r3();return;case I.plusSign:case I.dash:i3(e);return;case I.lessThan:a3();return;case I.greaterThan:o3();return;case I.equalsTo:case I.exclamationMark:c3(e);return;case I.tilde:Z(F.tilde,1);return}U(`Unexpected character '${String.fromCharCode(e)}'`,z.pos)}function Z(e,t){z.pos+=t,X(e)}function d3(){let e=z.pos,t=!1,n=!1;for(;;){if(z.pos>=B.length){U(`Unterminated regular expression`,e);return}let r=B.charCodeAt(z.pos);if(t)t=!1;else{if(r===I.leftSquareBracket)n=!0;else if(r===I.rightSquareBracket&&n)n=!1;else if(r===I.slash&&!n)break;t=r===I.backslash}++z.pos}++z.pos,_3(),X(F.regexp)}function f3(){for(;;){let e=B.charCodeAt(z.pos);if(e>=I.digit0&&e<=I.digit9||e===I.underscore)z.pos++;else break}}function p3(){for(z.pos+=2;;){let e=B.charCodeAt(z.pos);if(e>=I.digit0&&e<=I.digit9||e>=I.lowercaseA&&e<=I.lowercaseF||e>=I.uppercaseA&&e<=I.uppercaseF||e===I.underscore)z.pos++;else break}B.charCodeAt(z.pos)===I.lowercaseN?(++z.pos,X(F.bigint)):X(F.num)}function m3(e){let t=!1,n=!1;e||f3();let r=B.charCodeAt(z.pos);r===I.dot&&(++z.pos,f3(),r=B.charCodeAt(z.pos)),(r===I.uppercaseE||r===I.lowercaseE)&&(((r=B.charCodeAt(++z.pos))===I.plusSign||r===I.dash)&&++z.pos,f3(),r=B.charCodeAt(z.pos)),r===I.lowercaseN?(++z.pos,t=!0):r===I.lowercaseM&&(++z.pos,n=!0),X(t?F.bigint:n?F.decimal:F.num)}function h3(e){for(z.pos++;;){if(z.pos>=B.length){U(`Unterminated string constant`);return}let t=B.charCodeAt(z.pos);if(t===I.backslash)z.pos++;else if(t===e)break;z.pos++}z.pos++,X(F.string)}function g3(){for(;;){if(z.pos>=B.length){U(`Unterminated template`);return}let e=B.charCodeAt(z.pos);if(e===I.graveAccent||e===I.dollarSign&&B.charCodeAt(z.pos+1)===I.leftCurlyBrace){if(z.pos===z.start&&Y(F.template)){if(e===I.dollarSign){z.pos+=2,X(F.dollarBraceL);return}++z.pos,X(F.backQuote);return}X(F.template);return}e===I.backslash&&z.pos++,z.pos++}}function _3(){for(;z.pos<B.length;){let e=B.charCodeAt(z.pos);if(t4[e])z.pos++;else if(e===I.backslash){if(z.pos+=2,B.charCodeAt(z.pos)===I.leftCurlyBrace){for(;z.pos<B.length&&B.charCodeAt(z.pos)!==I.rightCurlyBrace;)z.pos++;z.pos++}}else break}}function v3(e,t=e.currentIndex()){let n=t+1;if(y3(e,n)){let r=e.identifierNameAtIndex(t);return{isType:!1,leftName:r,rightName:r,endIndex:n}}if(n++,y3(e,n))return{isType:!0,leftName:null,rightName:null,endIndex:n};if(n++,y3(e,n))return{isType:!1,leftName:e.identifierNameAtIndex(t),rightName:e.identifierNameAtIndex(t+2),endIndex:n};if(n++,y3(e,n))return{isType:!0,leftName:null,rightName:null,endIndex:n};throw Error(`Unexpected import/export specifier at ${t}`)}function y3(e,t){let n=e.tokens[t];return n.type===F.braceR||n.type===F.comma}var b3=new Map([[`quot`,`"`],[`amp`,`&`],[`apos`,`'`],[`lt`,`<`],[`gt`,`>`],[`nbsp`,`\xA0`],[`iexcl`,`¡`],[`cent`,`¢`],[`pound`,`£`],[`curren`,`¤`],[`yen`,`¥`],[`brvbar`,`¦`],[`sect`,`§`],[`uml`,`¨`],[`copy`,`©`],[`ordf`,`ª`],[`laquo`,`«`],[`not`,`¬`],[`shy`,`­`],[`reg`,`®`],[`macr`,`¯`],[`deg`,`°`],[`plusmn`,`±`],[`sup2`,`²`],[`sup3`,`³`],[`acute`,`´`],[`micro`,`µ`],[`para`,`¶`],[`middot`,`·`],[`cedil`,`¸`],[`sup1`,`¹`],[`ordm`,`º`],[`raquo`,`»`],[`frac14`,`¼`],[`frac12`,`½`],[`frac34`,`¾`],[`iquest`,`¿`],[`Agrave`,`À`],[`Aacute`,`Á`],[`Acirc`,`Â`],[`Atilde`,`Ã`],[`Auml`,`Ä`],[`Aring`,`Å`],[`AElig`,`Æ`],[`Ccedil`,`Ç`],[`Egrave`,`È`],[`Eacute`,`É`],[`Ecirc`,`Ê`],[`Euml`,`Ë`],[`Igrave`,`Ì`],[`Iacute`,`Í`],[`Icirc`,`Î`],[`Iuml`,`Ï`],[`ETH`,`Ð`],[`Ntilde`,`Ñ`],[`Ograve`,`Ò`],[`Oacute`,`Ó`],[`Ocirc`,`Ô`],[`Otilde`,`Õ`],[`Ouml`,`Ö`],[`times`,`×`],[`Oslash`,`Ø`],[`Ugrave`,`Ù`],[`Uacute`,`Ú`],[`Ucirc`,`Û`],[`Uuml`,`Ü`],[`Yacute`,`Ý`],[`THORN`,`Þ`],[`szlig`,`ß`],[`agrave`,`à`],[`aacute`,`á`],[`acirc`,`â`],[`atilde`,`ã`],[`auml`,`ä`],[`aring`,`å`],[`aelig`,`æ`],[`ccedil`,`ç`],[`egrave`,`è`],[`eacute`,`é`],[`ecirc`,`ê`],[`euml`,`ë`],[`igrave`,`ì`],[`iacute`,`í`],[`icirc`,`î`],[`iuml`,`ï`],[`eth`,`ð`],[`ntilde`,`ñ`],[`ograve`,`ò`],[`oacute`,`ó`],[`ocirc`,`ô`],[`otilde`,`õ`],[`ouml`,`ö`],[`divide`,`÷`],[`oslash`,`ø`],[`ugrave`,`ù`],[`uacute`,`ú`],[`ucirc`,`û`],[`uuml`,`ü`],[`yacute`,`ý`],[`thorn`,`þ`],[`yuml`,`ÿ`],[`OElig`,`Œ`],[`oelig`,`œ`],[`Scaron`,`Š`],[`scaron`,`š`],[`Yuml`,`Ÿ`],[`fnof`,`ƒ`],[`circ`,`ˆ`],[`tilde`,`˜`],[`Alpha`,`Α`],[`Beta`,`Β`],[`Gamma`,`Γ`],[`Delta`,`Δ`],[`Epsilon`,`Ε`],[`Zeta`,`Ζ`],[`Eta`,`Η`],[`Theta`,`Θ`],[`Iota`,`Ι`],[`Kappa`,`Κ`],[`Lambda`,`Λ`],[`Mu`,`Μ`],[`Nu`,`Ν`],[`Xi`,`Ξ`],[`Omicron`,`Ο`],[`Pi`,`Π`],[`Rho`,`Ρ`],[`Sigma`,`Σ`],[`Tau`,`Τ`],[`Upsilon`,`Υ`],[`Phi`,`Φ`],[`Chi`,`Χ`],[`Psi`,`Ψ`],[`Omega`,`Ω`],[`alpha`,`α`],[`beta`,`β`],[`gamma`,`γ`],[`delta`,`δ`],[`epsilon`,`ε`],[`zeta`,`ζ`],[`eta`,`η`],[`theta`,`θ`],[`iota`,`ι`],[`kappa`,`κ`],[`lambda`,`λ`],[`mu`,`μ`],[`nu`,`ν`],[`xi`,`ξ`],[`omicron`,`ο`],[`pi`,`π`],[`rho`,`ρ`],[`sigmaf`,`ς`],[`sigma`,`σ`],[`tau`,`τ`],[`upsilon`,`υ`],[`phi`,`φ`],[`chi`,`χ`],[`psi`,`ψ`],[`omega`,`ω`],[`thetasym`,`ϑ`],[`upsih`,`ϒ`],[`piv`,`ϖ`],[`ensp`,` `],[`emsp`,` `],[`thinsp`,` `],[`zwnj`,`‌`],[`zwj`,`‍`],[`lrm`,`‎`],[`rlm`,`‏`],[`ndash`,`–`],[`mdash`,`—`],[`lsquo`,`‘`],[`rsquo`,`’`],[`sbquo`,`‚`],[`ldquo`,`“`],[`rdquo`,`”`],[`bdquo`,`„`],[`dagger`,`†`],[`Dagger`,`‡`],[`bull`,`•`],[`hellip`,`…`],[`permil`,`‰`],[`prime`,`′`],[`Prime`,`″`],[`lsaquo`,`‹`],[`rsaquo`,`›`],[`oline`,`‾`],[`frasl`,`⁄`],[`euro`,`€`],[`image`,`ℑ`],[`weierp`,`℘`],[`real`,`ℜ`],[`trade`,`™`],[`alefsym`,`ℵ`],[`larr`,`←`],[`uarr`,`↑`],[`rarr`,`→`],[`darr`,`↓`],[`harr`,`↔`],[`crarr`,`↵`],[`lArr`,`⇐`],[`uArr`,`⇑`],[`rArr`,`⇒`],[`dArr`,`⇓`],[`hArr`,`⇔`],[`forall`,`∀`],[`part`,`∂`],[`exist`,`∃`],[`empty`,`∅`],[`nabla`,`∇`],[`isin`,`∈`],[`notin`,`∉`],[`ni`,`∋`],[`prod`,`∏`],[`sum`,`∑`],[`minus`,`−`],[`lowast`,`∗`],[`radic`,`√`],[`prop`,`∝`],[`infin`,`∞`],[`ang`,`∠`],[`and`,`∧`],[`or`,`∨`],[`cap`,`∩`],[`cup`,`∪`],[`int`,`∫`],[`there4`,`∴`],[`sim`,`∼`],[`cong`,`≅`],[`asymp`,`≈`],[`ne`,`≠`],[`equiv`,`≡`],[`le`,`≤`],[`ge`,`≥`],[`sub`,`⊂`],[`sup`,`⊃`],[`nsub`,`⊄`],[`sube`,`⊆`],[`supe`,`⊇`],[`oplus`,`⊕`],[`otimes`,`⊗`],[`perp`,`⊥`],[`sdot`,`⋅`],[`lceil`,`⌈`],[`rceil`,`⌉`],[`lfloor`,`⌊`],[`rfloor`,`⌋`],[`lang`,`〈`],[`rang`,`〉`],[`loz`,`◊`],[`spades`,`♠`],[`clubs`,`♣`],[`hearts`,`♥`],[`diams`,`♦`]]);function x3(e){let[t,n]=S3(e.jsxPragma||`React.createElement`),[r,i]=S3(e.jsxFragmentPragma||`React.Fragment`);return{base:t,suffix:n,fragmentBase:r,fragmentSuffix:i}}function S3(e){let t=e.indexOf(`.`);return t===-1&&(t=e.length),[e.slice(0,t),e.slice(t)]}var C3=class{getPrefixCode(){return``}getHoistedCode(){return``}getSuffixCode(){return``}},w3=class e extends C3{__init(){this.lastLineNumber=1}__init2(){this.lastIndex=0}__init3(){this.filenameVarName=null}__init4(){this.esmAutomaticImportNameResolutions={}}__init5(){this.cjsAutomaticModuleNameResolutions={}}constructor(t,n,r,i,a){super(),this.rootTransformer=t,this.tokens=n,this.importProcessor=r,this.nameManager=i,this.options=a,e.prototype.__init.call(this),e.prototype.__init2.call(this),e.prototype.__init3.call(this),e.prototype.__init4.call(this),e.prototype.__init5.call(this),this.jsxPragmaInfo=x3(a),this.isAutomaticRuntime=a.jsxRuntime===`automatic`,this.jsxImportSource=a.jsxImportSource||`react`}process(){return this.tokens.matches1(F.jsxTagStart)?(this.processJSXTag(),!0):!1}getPrefixCode(){let e=``;if(this.filenameVarName&&(e+=`const ${this.filenameVarName} = ${JSON.stringify(this.options.filePath||``)};`),this.isAutomaticRuntime){if(this.importProcessor)for(let[t,n]of Object.entries(this.cjsAutomaticModuleNameResolutions))e+=`var ${n} = require("${t}");`;else{let{createElement:t,...n}=this.esmAutomaticImportNameResolutions;t&&(e+=`import {createElement as ${t}} from "${this.jsxImportSource}";`);let r=Object.entries(n).map(([e,t])=>`${e} as ${t}`).join(`, `);if(r){let t=this.jsxImportSource+(this.options.production?`/jsx-runtime`:`/jsx-dev-runtime`);e+=`import {${r}} from "${t}";`}}}return e}processJSXTag(){let{jsxRole:e,start:t}=this.tokens.currentToken(),n=this.options.production?null:this.getElementLocationCode(t);this.isAutomaticRuntime&&e!==a4.KeyAfterPropSpread?this.transformTagToJSXFunc(n,e):this.transformTagToCreateElement(n)}getElementLocationCode(e){return`lineNumber: ${this.getLineNumberForIndex(e)}`}getLineNumberForIndex(e){let t=this.tokens.code;for(;this.lastIndex<e&&this.lastIndex<t.length;)t[this.lastIndex]===`
`&&this.lastLineNumber++,this.lastIndex++;return this.lastLineNumber}transformTagToJSXFunc(e,t){let n=t===a4.StaticChildren;this.tokens.replaceToken(this.getJSXFuncInvocationCode(n));let r=null;if(this.tokens.matches1(F.jsxTagEnd))this.tokens.replaceToken(`${this.getFragmentCode()}, {`),this.processAutomaticChildrenAndEndProps(t);else{if(this.processTagIntro(),this.tokens.appendCode(`, {`),r=this.processProps(!0),this.tokens.matches2(F.slash,F.jsxTagEnd))this.tokens.appendCode(`}`);else if(this.tokens.matches1(F.jsxTagEnd))this.tokens.removeToken(),this.processAutomaticChildrenAndEndProps(t);else throw Error(`Expected either /> or > at the end of the tag.`);r&&this.tokens.appendCode(`, ${r}`)}for(this.options.production||(r===null&&this.tokens.appendCode(`, void 0`),this.tokens.appendCode(`, ${n}, ${this.getDevSource(e)}, this`)),this.tokens.removeInitialToken();!this.tokens.matches1(F.jsxTagEnd);)this.tokens.removeToken();this.tokens.replaceToken(`)`)}transformTagToCreateElement(e){if(this.tokens.replaceToken(this.getCreateElementInvocationCode()),this.tokens.matches1(F.jsxTagEnd))this.tokens.replaceToken(`${this.getFragmentCode()}, null`),this.processChildren(!0);else if(this.processTagIntro(),this.processPropsObjectWithDevInfo(e),!this.tokens.matches2(F.slash,F.jsxTagEnd)){if(this.tokens.matches1(F.jsxTagEnd))this.tokens.removeToken(),this.processChildren(!0);else throw Error(`Expected either /> or > at the end of the tag.`)}for(this.tokens.removeInitialToken();!this.tokens.matches1(F.jsxTagEnd);)this.tokens.removeToken();this.tokens.replaceToken(`)`)}getJSXFuncInvocationCode(e){return this.options.production?e?this.claimAutoImportedFuncInvocation(`jsxs`,`/jsx-runtime`):this.claimAutoImportedFuncInvocation(`jsx`,`/jsx-runtime`):this.claimAutoImportedFuncInvocation(`jsxDEV`,`/jsx-dev-runtime`)}getCreateElementInvocationCode(){if(this.isAutomaticRuntime)return this.claimAutoImportedFuncInvocation(`createElement`,``);{let{jsxPragmaInfo:e}=this;return`${this.importProcessor&&this.importProcessor.getIdentifierReplacement(e.base)||e.base}${e.suffix}(`}}getFragmentCode(){if(this.isAutomaticRuntime)return this.claimAutoImportedName(`Fragment`,this.options.production?`/jsx-runtime`:`/jsx-dev-runtime`);{let{jsxPragmaInfo:e}=this;return(this.importProcessor&&this.importProcessor.getIdentifierReplacement(e.fragmentBase)||e.fragmentBase)+e.fragmentSuffix}}claimAutoImportedFuncInvocation(e,t){let n=this.claimAutoImportedName(e,t);return this.importProcessor?`${n}.call(void 0, `:`${n}(`}claimAutoImportedName(e,t){if(this.importProcessor){let n=this.jsxImportSource+t;return this.cjsAutomaticModuleNameResolutions[n]||(this.cjsAutomaticModuleNameResolutions[n]=this.importProcessor.getFreeIdentifierForPath(n)),`${this.cjsAutomaticModuleNameResolutions[n]}.${e}`}return this.esmAutomaticImportNameResolutions[e]||(this.esmAutomaticImportNameResolutions[e]=this.nameManager.claimFreeName(`_${e}`)),this.esmAutomaticImportNameResolutions[e]}processTagIntro(){let e=this.tokens.currentIndex()+1;for(;this.tokens.tokens[e].isType||!this.tokens.matches2AtIndex(e-1,F.jsxName,F.jsxName)&&!this.tokens.matches2AtIndex(e-1,F.greaterThan,F.jsxName)&&!this.tokens.matches1AtIndex(e,F.braceL)&&!this.tokens.matches1AtIndex(e,F.jsxTagEnd)&&!this.tokens.matches2AtIndex(e,F.slash,F.jsxTagEnd);)e++;if(e===this.tokens.currentIndex()+1){let e=this.tokens.identifierName();T3(e)&&this.tokens.replaceToken(`'${e}'`)}for(;this.tokens.currentIndex()<e;)this.rootTransformer.processToken()}processPropsObjectWithDevInfo(e){let t=this.options.production?``:`__self: this, __source: ${this.getDevSource(e)}`;!this.tokens.matches1(F.jsxName)&&!this.tokens.matches1(F.braceL)?t?this.tokens.appendCode(`, {${t}}`):this.tokens.appendCode(`, null`):(this.tokens.appendCode(`, {`),this.processProps(!1),t?this.tokens.appendCode(` ${t}}`):this.tokens.appendCode(`}`))}processProps(e){let t=null;for(;;){if(this.tokens.matches2(F.jsxName,F.eq)){let n=this.tokens.identifierName();if(e&&n===`key`){t!==null&&this.tokens.appendCode(t.replace(/[^\n]/g,``)),this.tokens.removeToken(),this.tokens.removeToken();let e=this.tokens.snapshot();this.processPropValue(),t=this.tokens.dangerouslyGetAndRemoveCodeSinceSnapshot(e);continue}this.processPropName(n),this.tokens.replaceToken(`: `),this.processPropValue()}else if(this.tokens.matches1(F.jsxName)){let e=this.tokens.identifierName();this.processPropName(e),this.tokens.appendCode(`: true`)}else if(this.tokens.matches1(F.braceL))this.tokens.replaceToken(``),this.rootTransformer.processBalancedCode(),this.tokens.replaceToken(``);else break;this.tokens.appendCode(`,`)}return t}processPropName(e){e.includes(`-`)?this.tokens.replaceToken(`'${e}'`):this.tokens.copyToken()}processPropValue(){this.tokens.matches1(F.braceL)?(this.tokens.replaceToken(``),this.rootTransformer.processBalancedCode(),this.tokens.replaceToken(``)):this.tokens.matches1(F.jsxTagStart)?this.processJSXTag():this.processStringPropValue()}processStringPropValue(){let e=this.tokens.currentToken(),t=this.tokens.code.slice(e.start+1,e.end-1),n=e6(t),r=t6(t);this.tokens.replaceToken(r+n)}processAutomaticChildrenAndEndProps(e){e===a4.StaticChildren?(this.tokens.appendCode(` children: [`),this.processChildren(!1),this.tokens.appendCode(`]}`)):(e===a4.OneChild&&this.tokens.appendCode(` children: `),this.processChildren(!1),this.tokens.appendCode(`}`))}processChildren(e){let t=e;for(;;){if(this.tokens.matches2(F.jsxTagStart,F.slash))return;let e=!1;if(this.tokens.matches1(F.braceL))this.tokens.matches2(F.braceL,F.braceR)?(this.tokens.replaceToken(``),this.tokens.replaceToken(``)):(this.tokens.replaceToken(t?`, `:``),this.rootTransformer.processBalancedCode(),this.tokens.replaceToken(``),e=!0);else if(this.tokens.matches1(F.jsxTagStart))this.tokens.appendCode(t?`, `:``),this.processJSXTag(),e=!0;else if(this.tokens.matches1(F.jsxText)||this.tokens.matches1(F.jsxEmptyText))e=this.processChildTextElement(t);else throw Error(`Unexpected token when processing JSX children.`);e&&(t=!0)}}processChildTextElement(e){let t=this.tokens.currentToken(),n=this.tokens.code.slice(t.start,t.end),r=e6(n),i=E3(n);return i===`""`?(this.tokens.replaceToken(r),!1):(this.tokens.replaceToken(`${e?`, `:``}${i}${r}`),!0)}getDevSource(e){return`{fileName: ${this.getFilenameVarName()}, ${e}}`}getFilenameVarName(){return this.filenameVarName||=this.nameManager.claimFreeName(`_jsxFileName`),this.filenameVarName}};function T3(e){let t=e.charCodeAt(0);return t>=I.lowercaseA&&t<=I.lowercaseZ}function E3(e){let t=``,n=``,r=!1,i=!1;for(let a=0;a<e.length;a++){let o=e[a];if(o===` `||o===`	`||o===`\r`)r||(n+=o);else if(o===`
`)n=``,r=!0;else{if(i&&r&&(t+=` `),t+=n,n=``,o===`&`){let{entity:n,newI:r}=n6(e,a+1);a=r-1,t+=n}else t+=o;i=!0,r=!1}}return r||(t+=n),JSON.stringify(t)}function e6(e){let t=0,n=0;for(let r of e)r===`
`?(t++,n=0):r===` `&&n++;return`
`.repeat(t)+` `.repeat(n)}function t6(e){let t=``;for(let n=0;n<e.length;n++){let r=e[n];if(r===`
`){if(/\s/.test(e[n+1]))for(t+=` `;n<e.length&&/\s/.test(e[n+1]);)n++;else t+=`
`}else if(r===`&`){let{entity:r,newI:i}=n6(e,n+1);t+=r,n=i-1}else t+=r}return JSON.stringify(t)}function n6(e,t){let n=``,r=0,i,a=t;if(e[a]===`#`){let t=10,n;if(a++,e[a]===`x`)for(t=16,a++,n=a;a<e.length&&i6(e.charCodeAt(a));)a++;else for(n=a;a<e.length&&r6(e.charCodeAt(a));)a++;if(e[a]===`;`){let r=e.slice(n,a);r&&(a++,i=String.fromCodePoint(parseInt(r,t)))}}else for(;a<e.length&&r++<10;){let t=e[a];if(a++,t===`;`){i=b3.get(n);break}n+=t}return i?{entity:i,newI:a}:{entity:`&`,newI:t}}function r6(e){return e>=I.digit0&&e<=I.digit9}function i6(e){return e>=I.digit0&&e<=I.digit9||e>=I.lowercaseA&&e<=I.lowercaseF||e>=I.uppercaseA&&e<=I.uppercaseF}function a6(e,t){let n=x3(t),r=new Set;for(let t=0;t<e.tokens.length;t++){let i=e.tokens[t];i.type!==F.name||i.isType||i.identifierRole!==W.Access&&i.identifierRole!==W.ObjectShorthand&&i.identifierRole!==W.ExportAccess||i.shadowsGlobal||r.add(e.identifierNameForToken(i)),i.type===F.jsxTagStart&&r.add(n.base),i.type===F.jsxTagStart&&t+1<e.tokens.length&&e.tokens[t+1].type===F.jsxTagEnd&&(r.add(n.base),r.add(n.fragmentBase)),i.type===F.jsxName&&i.identifierRole===W.Access&&(T3(e.identifierNameForToken(i))&&e.tokens[t+1].type!==F.dot||r.add(e.identifierNameForToken(i)))}return r}var o6=class e{__init(){this.nonTypeIdentifiers=new Set}__init2(){this.importInfoByPath=new Map}__init3(){this.importsToReplace=new Map}__init4(){this.identifierReplacements=new Map}__init5(){this.exportBindingsByLocalName=new Map}constructor(t,n,r,i,a,o,s){this.nameManager=t,this.tokens=n,this.enableLegacyTypeScriptModuleInterop=r,this.options=i,this.isTypeScriptTransformEnabled=a,this.keepUnusedImports=o,this.helperManager=s,e.prototype.__init.call(this),e.prototype.__init2.call(this),e.prototype.__init3.call(this),e.prototype.__init4.call(this),e.prototype.__init5.call(this)}preprocessTokens(){for(let e=0;e<this.tokens.tokens.length;e++)this.tokens.matches1AtIndex(e,F._import)&&!this.tokens.matches3AtIndex(e,F._import,F.name,F.eq)&&this.preprocessImportAtIndex(e),this.tokens.matches1AtIndex(e,F._export)&&!this.tokens.matches2AtIndex(e,F._export,F.eq)&&this.preprocessExportAtIndex(e);this.generateImportReplacements()}pruneTypeOnlyImports(){this.nonTypeIdentifiers=a6(this.tokens,this.options);for(let[e,t]of this.importInfoByPath.entries())t.hasBareImport||t.hasStarExport||t.exportStarNames.length>0||t.namedExports.length>0||[...t.defaultNames,...t.wildcardNames,...t.namedImports.map(({localName:e})=>e)].every(e=>this.shouldAutomaticallyElideImportedName(e))&&this.importsToReplace.set(e,``)}shouldAutomaticallyElideImportedName(e){return this.isTypeScriptTransformEnabled&&!this.keepUnusedImports&&!this.nonTypeIdentifiers.has(e)}generateImportReplacements(){for(let[e,t]of this.importInfoByPath.entries()){let{defaultNames:n,wildcardNames:r,namedImports:i,namedExports:a,exportStarNames:o,hasStarExport:s}=t;if(n.length===0&&r.length===0&&i.length===0&&a.length===0&&o.length===0&&!s){this.importsToReplace.set(e,`require('${e}');`);continue}let c=this.getFreeIdentifierForPath(e),l;l=this.enableLegacyTypeScriptModuleInterop?c:r.length>0?r[0]:this.getFreeIdentifierForPath(e);let u=`var ${c} = require('${e}');`;if(r.length>0)for(let e of r){let t=this.enableLegacyTypeScriptModuleInterop?c:`${this.helperManager.getHelperName(`interopRequireWildcard`)}(${c})`;u+=` var ${e} = ${t};`}else o.length>0&&l!==c?u+=` var ${l} = ${this.helperManager.getHelperName(`interopRequireWildcard`)}(${c});`:n.length>0&&l!==c&&(u+=` var ${l} = ${this.helperManager.getHelperName(`interopRequireDefault`)}(${c});`);for(let{importedName:e,localName:t}of a)u+=` ${this.helperManager.getHelperName(`createNamedExportFrom`)}(${c}, '${t}', '${e}');`;for(let e of o)u+=` exports.${e} = ${l};`;s&&(u+=` ${this.helperManager.getHelperName(`createStarExport`)}(${c});`),this.importsToReplace.set(e,u);for(let e of n)this.identifierReplacements.set(e,`${l}.default`);for(let{importedName:e,localName:t}of i)this.identifierReplacements.set(t,`${c}.${e}`)}}getFreeIdentifierForPath(e){let t=e.split(`/`),n=t[t.length-1].replace(/\W/g,``);return this.nameManager.claimFreeName(`_${n}`)}preprocessImportAtIndex(e){let t=[],n=[],r=[];if(e++,(this.tokens.matchesContextualAtIndex(e,P._type)||this.tokens.matches1AtIndex(e,F._typeof))&&!this.tokens.matches1AtIndex(e+1,F.comma)&&!this.tokens.matchesContextualAtIndex(e+1,P._from)||this.tokens.matches1AtIndex(e,F.parenL))return;if(this.tokens.matches1AtIndex(e,F.name)&&(t.push(this.tokens.identifierNameAtIndex(e)),e++,this.tokens.matches1AtIndex(e,F.comma)&&e++),this.tokens.matches1AtIndex(e,F.star)&&(e+=2,n.push(this.tokens.identifierNameAtIndex(e)),e++),this.tokens.matches1AtIndex(e,F.braceL)){let n=this.getNamedImports(e+1);e=n.newIndex;for(let e of n.namedImports)e.importedName==="default"?t.push(e.localName):r.push(e)}if(this.tokens.matchesContextualAtIndex(e,P._from)&&e++,!this.tokens.matches1AtIndex(e,F.string))throw Error(`Expected string token at the end of import statement.`);let i=this.tokens.stringValueAtIndex(e),a=this.getImportInfo(i);a.defaultNames.push(...t),a.wildcardNames.push(...n),a.namedImports.push(...r),t.length===0&&n.length===0&&r.length===0&&(a.hasBareImport=!0)}preprocessExportAtIndex(e){if(this.tokens.matches2AtIndex(e,F._export,F._var)||this.tokens.matches2AtIndex(e,F._export,F._let)||this.tokens.matches2AtIndex(e,F._export,F._const))this.preprocessVarExportAtIndex(e);else if(this.tokens.matches2AtIndex(e,F._export,F._function)||this.tokens.matches2AtIndex(e,F._export,F._class)){let t=this.tokens.identifierNameAtIndex(e+2);this.addExportBinding(t,t)}else if(this.tokens.matches3AtIndex(e,F._export,F.name,F._function)){let t=this.tokens.identifierNameAtIndex(e+3);this.addExportBinding(t,t)}else this.tokens.matches2AtIndex(e,F._export,F.braceL)?this.preprocessNamedExportAtIndex(e):this.tokens.matches2AtIndex(e,F._export,F.star)&&this.preprocessExportStarAtIndex(e)}preprocessVarExportAtIndex(e){let t=0;for(let n=e+2;;n++)if(this.tokens.matches1AtIndex(n,F.braceL)||this.tokens.matches1AtIndex(n,F.dollarBraceL)||this.tokens.matches1AtIndex(n,F.bracketL))t++;else if(this.tokens.matches1AtIndex(n,F.braceR)||this.tokens.matches1AtIndex(n,F.bracketR))t--;else if(t===0&&!this.tokens.matches1AtIndex(n,F.name))break;else if(this.tokens.matches1AtIndex(1,F.eq)){let e=this.tokens.currentToken().rhsEndIndex;if(e==null)throw Error(`Expected = token with an end index.`);n=e-1}else if(o4(this.tokens.tokens[n])){let e=this.tokens.identifierNameAtIndex(n);this.identifierReplacements.set(e,`exports.${e}`)}}preprocessNamedExportAtIndex(e){e+=2;let{newIndex:t,namedImports:n}=this.getNamedImports(e);if(e=t,this.tokens.matchesContextualAtIndex(e,P._from))e++;else{for(let{importedName:e,localName:t}of n)this.addExportBinding(e,t);return}if(!this.tokens.matches1AtIndex(e,F.string))throw Error(`Expected string token at the end of import statement.`);let r=this.tokens.stringValueAtIndex(e);this.getImportInfo(r).namedExports.push(...n)}preprocessExportStarAtIndex(e){let t=null;if(this.tokens.matches3AtIndex(e,F._export,F.star,F._as)?(e+=3,t=this.tokens.identifierNameAtIndex(e),e+=2):e+=3,!this.tokens.matches1AtIndex(e,F.string))throw Error(`Expected string token at the end of star export statement.`);let n=this.tokens.stringValueAtIndex(e),r=this.getImportInfo(n);t===null?r.hasStarExport=!0:r.exportStarNames.push(t)}getNamedImports(e){let t=[];for(;;){if(this.tokens.matches1AtIndex(e,F.braceR)){e++;break}let n=v3(this.tokens,e);if(e=n.endIndex,n.isType||t.push({importedName:n.leftName,localName:n.rightName}),this.tokens.matches2AtIndex(e,F.comma,F.braceR)){e+=2;break}if(this.tokens.matches1AtIndex(e,F.braceR)){e++;break}if(this.tokens.matches1AtIndex(e,F.comma))e++;else throw Error(`Unexpected token: ${JSON.stringify(this.tokens.tokens[e])}`)}return{newIndex:e,namedImports:t}}getImportInfo(e){let t=this.importInfoByPath.get(e);if(t)return t;let n={defaultNames:[],wildcardNames:[],namedImports:[],namedExports:[],hasBareImport:!1,exportStarNames:[],hasStarExport:!1};return this.importInfoByPath.set(e,n),n}addExportBinding(e,t){this.exportBindingsByLocalName.has(e)||this.exportBindingsByLocalName.set(e,[]),this.exportBindingsByLocalName.get(e).push(t)}claimImportCode(e){let t=this.importsToReplace.get(e);return this.importsToReplace.set(e,``),t||``}getIdentifierReplacement(e){return this.identifierReplacements.get(e)||null}resolveExportBinding(e){let t=this.exportBindingsByLocalName.get(e);return!t||t.length===0?null:t.map(e=>`exports.${e}`).join(` = `)}getGlobalNames(){return new Set([...this.identifierReplacements.keys(),...this.exportBindingsByLocalName.keys()])}},s6=44,c6=59,l6=`ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/`,u6=new Uint8Array(64),d6=new Uint8Array(128);for(let e=0;e<l6.length;e++){let t=l6.charCodeAt(e);u6[e]=t,d6[t]=e}function f6(e,t,n){let r=t-n;r=r<0?-r<<1|1:r<<1;do{let t=r&31;(r>>>=5)>0&&(t|=32),e.write(u6[t])}while(r>0);return t}var p6=16384,m6=typeof TextDecoder<`u`?new TextDecoder:typeof Buffer<`u`?{decode(e){return Buffer.from(e.buffer,e.byteOffset,e.byteLength).toString()}}:{decode(e){let t=``;for(let n=0;n<e.length;n++)t+=String.fromCharCode(e[n]);return t}},h6=class{constructor(){this.pos=0,this.out=``,this.buffer=new Uint8Array(p6)}write(e){let{buffer:t}=this;t[this.pos++]=e,this.pos===p6&&(this.out+=m6.decode(t),this.pos=0)}flush(){let{buffer:e,out:t,pos:n}=this;return n>0?t+m6.decode(e.subarray(0,n)):t}};function g6(e){let t=new h6,n=0,r=0,i=0,a=0;for(let o=0;o<e.length;o++){let s=e[o];if(o>0&&t.write(c6),s.length===0)continue;let c=0;for(let e=0;e<s.length;e++){let o=s[e];e>0&&t.write(s6),c=f6(t,o[0],c),o.length!==1&&(n=f6(t,o[1],n),r=f6(t,o[2],r),i=f6(t,o[3],i),o.length!==4&&(a=f6(t,o[4],a)))}}return t.flush()}var _6=`ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/`,v6=new Uint8Array(64),y6=new Uint8Array(128);for(let e=0;e<_6.length;e++){let t=_6.charCodeAt(e);v6[e]=t,y6[t]=e}t(((e,t,n)=>{var r;(function(n,i){typeof e==`object`&&t!==void 0?t.exports=i():typeof r==`function`&&r.amd?r(i):(n=typeof globalThis<`u`?globalThis:n||self,n.resolveURI=i())})(n,(function(){let e=/^[\w+.-]+:\/\//,t=/^([\w+.-]+:)\/\/([^@/#?]*@)?([^:/#?]*)(:\d+)?(\/[^#?]*)?(\?[^#]*)?(#.*)?/,n=/^file:(?:\/\/((?![a-z]:)[^/#?]*)?)?(\/?[^#?]*)(\?[^#]*)?(#.*)?/i;function r(e){return e.startsWith(`/`)}function i(e){return/^[.?#]/.test(e)}function a(e){let n=t.exec(e);return o(n[1],n[2]||``,n[3],n[4]||``,n[5]||`/`,n[6]||``,n[7]||``)}function o(e,t,n,r,i,a,o){return{scheme:e,user:t,host:n,port:r,path:i,query:a,hash:o,type:7}}function s(t){if(t.startsWith(`//`)){let e=a(`http:`+t);return e.scheme=``,e.type=6,e}if(r(t)){let e=a(`http://foo.com`+t);return e.scheme=``,e.host=``,e.type=5,e}if(t.startsWith(`file:`))return function(e){let t=n.exec(e),i=t[2];return o(`file:`,``,t[1]||``,``,r(i)?i:`/`+i,t[3]||``,t[4]||``)}(t);if(function(t){return e.test(t)}(t))return a(t);let i=a(`http://foo.com/`+t);return i.scheme=``,i.host=``,i.type=t?t.startsWith(`?`)?3:t.startsWith(`#`)?2:4:1,i}function c(e){if(e.endsWith(`/..`))return e;let t=e.lastIndexOf(`/`);return e.slice(0,t+1)}function l(e,t){u(t,t.type),e.path=e.path===`/`?t.path:c(t.path)+e.path}function u(e,t){let n=t<=4,r=e.path.split(`/`),i=1,a=0,o=!1;for(let e=1;e<r.length;e++){let t=r[e];t?(o=!1,t!==`.`&&(t===`..`?a?(o=!0,a--,i--):n&&(r[i++]=t):(r[i++]=t,a++))):o=!0}let s=``;for(let e=1;e<i;e++)s+=`/`+r[e];(!s||o&&!s.endsWith(`/..`))&&(s+=`/`),e.path=s}return function(e,t){if(!e&&!t)return``;let n=s(e),r=n.type;if(t&&r!==7){let e=s(t),i=e.type;switch(r){case 1:n.hash=e.hash;case 2:n.query=e.query;case 3:case 4:l(n,e);case 5:n.user=e.user,n.host=e.host,n.port=e.port;case 6:n.scheme=e.scheme}i>r&&(r=i)}u(n,r);let a=n.query+n.hash;switch(r){case 2:case 3:return a;case 4:{let r=n.path.slice(1);return r?i(t||e)&&!i(r)?`./`+r+a:r+a:a||`.`}case 5:return n.path+a;default:return n.scheme+`//`+n.user+n.host+n.port+n.path+a}}}))}))();var b6=class{constructor(){this._indexes={__proto__:null},this.array=[]}};function x6(e){return e}function S6(e,t){let n=function(e,t){return x6(e)._indexes[t]}(e,t);if(n!==void 0)return n;let{array:r,_indexes:i}=x6(e);return i[t]=r.push(t)-1}var C6=0,w6=1,T6=2,E6=3,eb=4,tb=-1,nb=class{constructor({file:e,sourceRoot:t}={}){this._names=new b6,this._sources=new b6,this._sourcesContent=[],this._mappings=[],this.file=e,this.sourceRoot=t,this._ignoreList=new b6}};function rb(e){return e}var ib=(e,t,n,r,i,a,o,s)=>ob(!0,e,t,n,r,i,a,o,s);function ab(e){let t=function(e){let{_mappings:t,_sources:n,_sourcesContent:r,_names:i,_ignoreList:a}=rb(e);return lb(t),{version:3,file:e.file||void 0,names:i.array,sourceRoot:e.sourceRoot||void 0,sources:n.array,sourcesContent:r,mappings:t,ignoreList:a.array}}(e);return Object.assign({},t,{mappings:g6(t.mappings)})}function ob(e,t,n,r,i,a,o,s,c){let{_mappings:l,_sources:u,_sourcesContent:d,_names:f}=rb(t),p=function(e,t){for(let n=e.length;n<=t;n++)e[n]=[];return e[t]}(l,n),m=sb(p,r);if(!i)return e&&function(e,t){return t===0||e[t-1].length===1}(p,m)?void 0:cb(p,m,[r]);let h=S6(u,i),g=s?S6(f,s):tb;if(h===d.length&&(d[h]=c??null),!(e&&ub(p,m,h,a,o,g)))return cb(p,m,s?[r,h,a,o,g]:[r,h,a,o])}function sb(e,t){let n=e.length;for(let r=n-1;r>=0&&!(t>=e[r][C6]);n=r--);return n}function cb(e,t,n){for(let n=e.length;n>t;n--)e[n]=e[n-1];e[t]=n}function lb(e){let{length:t}=e,n=t;for(let t=n-1;t>=0&&!(e[t].length>0);n=t,t--);n<t&&(e.length=n)}function ub(e,t,n,r,i,a){if(t===0)return!1;let o=e[t-1];return o.length!==1&&n===o[w6]&&r===o[T6]&&i===o[E6]&&a===(o.length===5?o[eb]:tb)}function db({code:e,mappings:t},n,r,i,a){let o=fb(i,a),s=new nb({file:r.compiledFilename}),c=0,l=t[0];for(;l===void 0&&c<t.length-1;)c++,l=t[c];let u=0,d=0;l!==d&&ib(s,u,0,n,u,0);for(let r=0;r<e.length;r++){if(r===l){let e=l-d,i=o[c];for(ib(s,u,e,n,u,i);(l===r||l===void 0)&&c<t.length-1;)c++,l=t[c]}e.charCodeAt(r)===I.lineFeed&&(u++,d=r+1,l!==d&&ib(s,u,0,n,u,0))}let{sourceRoot:f,sourcesContent:p,...m}=ab(s);return m}function fb(e,t){let n=Array(t.length),r=0,i=t[r].start,a=0;for(let o=0;o<e.length;o++)o===i&&(n[r]=i-a,r++,i=t[r].start),e.charCodeAt(o)===I.lineFeed&&(a=o+1);return n}var pb={require:`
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
  `},mb=class e{__init(){this.helperNames={}}__init2(){this.createRequireName=null}constructor(t){this.nameManager=t,e.prototype.__init.call(this),e.prototype.__init2.call(this)}getHelperName(e){let t=this.helperNames[e];return t||(t=this.nameManager.claimFreeName(`_${e}`),this.helperNames[e]=t,t)}emitHelpers(){let e=``;this.helperNames.optionalChainDelete&&this.getHelperName(`optionalChain`),this.helperNames.asyncOptionalChainDelete&&this.getHelperName(`asyncOptionalChain`);for(let[t,n]of Object.entries(pb)){let r=this.helperNames[t],i=n;t===`optionalChainDelete`?i=i.replace(`OPTIONAL_CHAIN_NAME`,this.helperNames.optionalChain):t===`asyncOptionalChainDelete`?i=i.replace(`ASYNC_OPTIONAL_CHAIN_NAME`,this.helperNames.asyncOptionalChain):t===`require`&&(this.createRequireName===null&&(this.createRequireName=this.nameManager.claimFreeName(`_createRequire`)),i=i.replace(/CREATE_REQUIRE_NAME/g,this.createRequireName)),r&&(e+=` `,e+=i.replace(t,r).replace(/\s+/g,` `).trim())}return e}};function hb(e,t,n){gb(e,n)&&_b(e,t,n)}function gb(e,t){for(let n of e.tokens)if(n.type===F.name&&!n.isType&&s4(n)&&t.has(e.identifierNameForToken(n)))return!0;return!1}function _b(e,t,n){let r=[],i=t.length-1;for(let a=e.tokens.length-1;;a--){for(;r.length>0&&r[r.length-1].startTokenIndex===a+1;)r.pop();for(;i>=0&&t[i].endTokenIndex===a+1;)r.push(t[i]),i--;if(a<0)break;let o=e.tokens[a],s=e.identifierNameForToken(o);if(r.length>1&&!o.isType&&o.type===F.name&&n.has(s)){if(l4(o))vb(r[r.length-1],e,s);else if(u4(o)){let t=r.length-1;for(;t>0&&!r[t].isFunctionScope;)t--;if(t<0)throw Error(`Did not find parent function scope.`);vb(r[t],e,s)}}}if(r.length>0)throw Error(`Expected empty scope stack after processing file.`)}function vb(e,t,n){for(let r=e.startTokenIndex;r<e.endTokenIndex;r++){let e=t.tokens[r];(e.type===F.name||e.type===F.jsxName)&&t.identifierNameForToken(e)===n&&(e.shadowsGlobal=!0)}}function yb(e,t){let n=[];for(let r of t)r.type===F.name&&n.push(e.slice(r.start,r.end));return n}var bb=class e{__init(){this.usedNames=new Set}constructor(t,n){e.prototype.__init.call(this),this.usedNames=new Set(yb(t,n))}claimFreeName(e){let t=this.findFreeName(e);return this.usedNames.add(t),t}findFreeName(e){if(!this.usedNames.has(e))return e;let t=2;for(;this.usedNames.has(e+String(t));)t++;return e+String(t)}},xb=t(((e,t,n)=>{var r=n&&n.__extends||(function(){var e=function(t,n){return e=Object.setPrototypeOf||{__proto__:[]}instanceof Array&&function(e,t){e.__proto__=t}||function(e,t){for(var n in t)t.hasOwnProperty(n)&&(e[n]=t[n])},e(t,n)};return function(t,n){e(t,n);function r(){this.constructor=t}t.prototype=n===null?Object.create(n):(r.prototype=n.prototype,new r)}})();Object.defineProperty(e,"__esModule",{value:!0}),e.DetailContext=e.NoopContext=e.VError=void 0;var i=function(e){r(t,e);function t(n,r){var i=e.call(this,r)||this;return i.path=n,Object.setPrototypeOf(i,t.prototype),i}return t}(Error);e.VError=i,e.NoopContext=function(){function e(){}return e.prototype.fail=function(e,t,n){return!1},e.prototype.unionResolver=function(){return this},e.prototype.createContext=function(){return this},e.prototype.resolveUnion=function(e){},e}();var a=function(){function e(){this._propNames=[``],this._messages=[null],this._score=0}return e.prototype.fail=function(e,t,n){return this._propNames.push(e),this._messages.push(t),this._score+=n,!1},e.prototype.unionResolver=function(){return new o},e.prototype.resolveUnion=function(e){for(var t,n,r=e,i=null,a=0,o=r.contexts;a<o.length;a++){var s=o[a];(!i||s._score>=i._score)&&(i=s)}i&&i._score>0&&((t=this._propNames).push.apply(t,i._propNames),(n=this._messages).push.apply(n,i._messages))},e.prototype.getError=function(e){for(var t=[],n=this._propNames.length-1;n>=0;n--){var r=this._propNames[n];e+=typeof r==`number`?`[`+r+`]`:r?`.`+r:``;var a=this._messages[n];a&&t.push(e+` `+a)}return new i(e,t.join(`; `))},e.prototype.getErrorDetail=function(e){for(var t=[],n=this._propNames.length-1;n>=0;n--){var r=this._propNames[n];e+=typeof r==`number`?`[`+r+`]`:r?`.`+r:``;var i=this._messages[n];i&&t.push({path:e,message:i})}for(var a=null,n=t.length-1;n>=0;n--)a&&(t[n].nested=[a]),a=t[n];return a},e}();e.DetailContext=a;var o=function(){function e(){this.contexts=[]}return e.prototype.createContext=function(){var e=new a;return this.contexts.push(e),e},e}()})),Sb=t(((e,t,n)=>{var r=n&&n.__extends||(function(){var e=function(t,n){return e=Object.setPrototypeOf||{__proto__:[]}instanceof Array&&function(e,t){e.__proto__=t}||function(e,t){for(var n in t)t.hasOwnProperty(n)&&(e[n]=t[n])},e(t,n)};return function(t,n){e(t,n);function r(){this.constructor=t}t.prototype=n===null?Object.create(n):(r.prototype=n.prototype,new r)}})();Object.defineProperty(e,"__esModule",{value:!0}),e.basicTypes=e.BasicType=e.TParamList=e.TParam=e.param=e.TFunc=e.func=e.TProp=e.TOptional=e.opt=e.TIface=e.iface=e.TEnumLiteral=e.enumlit=e.TEnumType=e.enumtype=e.TIntersection=e.intersection=e.TUnion=e.union=e.TTuple=e.tuple=e.TArray=e.array=e.TLiteral=e.lit=e.TName=e.name=e.TType=void 0;var i=xb(),a=function(){};e.TType=a;function o(e){return typeof e==`string`?c(e):e}function s(e,t){var n=e[t];if(!n)throw Error(`Unknown type `+t);return n}function c(e){return new l(e)}e.name=c;var l=function(e){r(t,e);function t(t){var n=e.call(this)||this;return n.name=t,n._failMsg=`is not a `+t,n}return t.prototype.getChecker=function(e,n,r){var i=this,a=s(e,this.name),o=a.getChecker(e,n,r);return a instanceof re||a instanceof t?o:function(e,t){return o(e,t)?!0:t.fail(null,i._failMsg,0)}},t}(a);e.TName=l,e.lit=function(e){return new u(e)};var u=function(e){r(t,e);function t(t){var n=e.call(this)||this;return n.value=t,n.name=JSON.stringify(t),n._failMsg=`is not `+n.name,n}return t.prototype.getChecker=function(e,t){var n=this;return function(e,t){return e===n.value||t.fail(null,n._failMsg,-1)}},t}(a);e.TLiteral=u,e.array=function(e){return new d(o(e))};var d=function(e){r(t,e);function t(t){var n=e.call(this)||this;return n.ttype=t,n}return t.prototype.getChecker=function(e,t){var n=this.ttype.getChecker(e,t);return function(e,t){if(!Array.isArray(e))return t.fail(null,`is not an array`,0);for(var r=0;r<e.length;r++)if(!n(e[r],t))return t.fail(r,null,1);return!0}},t}(a);e.TArray=d,e.tuple=function(){return new f([...arguments].map(function(e){return o(e)}))};var f=function(e){r(t,e);function t(t){var n=e.call(this)||this;return n.ttypes=t,n}return t.prototype.getChecker=function(e,t){var n=this.ttypes.map(function(n){return n.getChecker(e,t)}),r=function(e,t){if(!Array.isArray(e))return t.fail(null,`is not an array`,0);for(var r=0;r<n.length;r++)if(!n[r](e[r],t))return t.fail(r,null,1);return!0};return t?function(e,t){return r(e,t)?e.length<=n.length||t.fail(n.length,`is extraneous`,2):!1}:r},t}(a);e.TTuple=f,e.union=function(){return new p([...arguments].map(function(e){return o(e)}))};var p=function(e){r(t,e);function t(t){var n=e.call(this)||this;n.ttypes=t;var r=t.map(function(e){return e instanceof l||e instanceof u?e.name:null}).filter(function(e){return e}),i=t.length-r.length;return r.length?(i>0&&r.push(i+` more`),n._failMsg=`is none of `+r.join(`, `)):n._failMsg=`is none of `+i+` types`,n}return t.prototype.getChecker=function(e,t){var n=this,r=this.ttypes.map(function(n){return n.getChecker(e,t)});return function(e,t){for(var i=t.unionResolver(),a=0;a<r.length;a++)if(r[a](e,i.createContext()))return!0;return t.resolveUnion(i),t.fail(null,n._failMsg,0)}},t}(a);e.TUnion=p,e.intersection=function(){return new m([...arguments].map(function(e){return o(e)}))};var m=function(e){r(t,e);function t(t){var n=e.call(this)||this;return n.ttypes=t,n}return t.prototype.getChecker=function(e,t){var n=new Set,r=this.ttypes.map(function(r){return r.getChecker(e,t,n)});return function(e,t){return r.every(function(n){return n(e,t)})?!0:t.fail(null,null,0)}},t}(a);e.TIntersection=m,e.enumtype=function(e){return new h(e)};var h=function(e){r(t,e);function t(t){var n=e.call(this)||this;return n.members=t,n.validValues=new Set,n._failMsg=`is not a valid enum value`,n.validValues=new Set(Object.keys(t).map(function(e){return t[e]})),n}return t.prototype.getChecker=function(e,t){var n=this;return function(e,t){return n.validValues.has(e)?!0:t.fail(null,n._failMsg,0)}},t}(a);e.TEnumType=h,e.enumlit=function(e,t){return new g(e,t)};var g=function(e){r(t,e);function t(t,n){var r=e.call(this)||this;return r.enumName=t,r.prop=n,r._failMsg=`is not `+t+`.`+n,r}return t.prototype.getChecker=function(e,t){var n=this,r=s(e,this.enumName);if(!(r instanceof h))throw Error(`Type `+this.enumName+` used in enumlit is not an enum type`);var i=r.members[this.prop];if(!r.members.hasOwnProperty(this.prop))throw Error(`Unknown value `+this.enumName+`.`+this.prop+` used in enumlit`);return function(e,t){return e===i||t.fail(null,n._failMsg,-1)}},t}(a);e.TEnumLiteral=g,e.iface=function(e,t){return new _(e,function(e){return Object.keys(e).map(function(t){return function(e,t){return t instanceof ee?new v(e,t.ttype,!0):new v(e,o(t),!1)}(t,e[t])})}(t))};var _=function(e){r(t,e);function t(t,n){var r=e.call(this)||this;return r.bases=t,r.props=n,r.propSet=new Set(n.map(function(e){return e.name})),r}return t.prototype.getChecker=function(e,t,n){var r=this,a=this.bases.map(function(n){return s(e,n).getChecker(e,t)}),o=this.props.map(function(n){return n.ttype.getChecker(e,t)}),c=new i.NoopContext,l=this.props.map(function(e,t){return!e.isOpt&&!o[t](void 0,c)}),u=function(e,t){if(typeof e!=`object`||!e)return t.fail(null,`is not an object`,0);for(var n=0;n<a.length;n++)if(!a[n](e,t))return!1;for(var n=0;n<o.length;n++){var i=r.props[n].name,s=e[i];if(s===void 0){if(l[n])return t.fail(i,`is missing`,1)}else if(!o[n](s,t))return t.fail(i,null,1)}return!0};if(!t)return u;var d=this.propSet;return n&&(this.propSet.forEach(function(e){return n.add(e)}),d=n),function(e,t){if(!u(e,t))return!1;for(var n in e)if(!d.has(n))return t.fail(n,`is extraneous`,2);return!0}},t}(a);e.TIface=_,e.opt=function(e){return new ee(o(e))};var ee=function(e){r(t,e);function t(t){var n=e.call(this)||this;return n.ttype=t,n}return t.prototype.getChecker=function(e,t){var n=this.ttype.getChecker(e,t);return function(e,t){return e===void 0||n(e,t)}},t}(a);e.TOptional=ee;var v=function(e,t,n){this.name=e,this.ttype=t,this.isOpt=n};e.TProp=v,e.func=function(e){return new te(new ne([...arguments].slice(1)),o(e))};var te=function(e){r(t,e);function t(t,n){var r=e.call(this)||this;return r.paramList=t,r.result=n,r}return t.prototype.getChecker=function(e,t){return function(e,t){return typeof e==`function`||t.fail(null,`is not a function`,0)}},t}(a);e.TFunc=te,e.param=function(e,t,n){return new y(e,o(t),!!n)};var y=function(e,t,n){this.name=e,this.ttype=t,this.isOpt=n};e.TParam=y;var ne=function(e){r(t,e);function t(t){var n=e.call(this)||this;return n.params=t,n}return t.prototype.getChecker=function(e,t){var n=this,r=this.params.map(function(n){return n.ttype.getChecker(e,t)}),a=new i.NoopContext,o=this.params.map(function(e,t){return!e.isOpt&&!r[t](void 0,a)}),s=function(e,t){if(!Array.isArray(e))return t.fail(null,`is not an array`,0);for(var i=0;i<r.length;i++){var a=n.params[i];if(e[i]===void 0){if(o[i])return t.fail(a.name,`is missing`,1)}else if(!r[i](e[i],t))return t.fail(a.name,null,1)}return!0};return t?function(e,t){return s(e,t)?e.length<=r.length||t.fail(r.length,`is extraneous`,2):!1}:s},t}(a);e.TParamList=ne;var re=function(e){r(t,e);function t(t,n){var r=e.call(this)||this;return r.validator=t,r.message=n,r}return t.prototype.getChecker=function(e,t){var n=this;return function(e,t){return n.validator(e)?!0:t.fail(null,n.message,0)}},t}(a);e.BasicType=re,e.basicTypes={any:new re(function(e){return!0},`is invalid`),number:new re(function(e){return typeof e==`number`},`is not a number`),object:new re(function(e){return typeof e==`object`&&e},`is not an object`),boolean:new re(function(e){return typeof e==`boolean`},`is not a boolean`),string:new re(function(e){return typeof e==`string`},`is not a string`),symbol:new re(function(e){return typeof e==`symbol`},`is not a symbol`),void:new re(function(e){return e==null},`is not void`),undefined:new re(function(e){return e===void 0},`is not undefined`),null:new re(function(e){return e===null},`is not null`),never:new re(function(e){return!1},`is unexpected`),Date:new re(ae(`[object Date]`),`is not a Date`),RegExp:new re(ae(`[object RegExp]`),`is not a RegExp`)};var ie=Object.prototype.toString;function ae(e){return function(t){return typeof t==`object`&&t&&ie.call(t)===e}}typeof Buffer<`u`&&(e.basicTypes.Buffer=new re(function(e){return Buffer.isBuffer(e)},`is not a Buffer`));for(var oe=function(t){e.basicTypes[t.name]=new re(function(e){return e instanceof t},`is not a `+t.name)},se=0,ce=[Int8Array,Uint8Array,Uint8ClampedArray,Int16Array,Uint16Array,Int32Array,Uint32Array,Float32Array,Float64Array,ArrayBuffer];se<ce.length;se++)oe(ce[se])})),Cb=e(t(((e,t,n)=>{var r=n&&n.__spreadArrays||function(){for(var e=0,t=0,n=arguments.length;t<n;t++)e+=arguments[t].length;for(var r=Array(e),i=0,t=0;t<n;t++)for(var a=arguments[t],o=0,s=a.length;o<s;o++,i++)r[i]=a[o];return r};Object.defineProperty(e,"__esModule",{value:!0}),e.Checker=e.createCheckers=void 0;var i=Sb(),a=xb(),o=Sb();Object.defineProperty(e,"TArray",{enumerable:!0,get:function(){return o.TArray}}),Object.defineProperty(e,"TEnumType",{enumerable:!0,get:function(){return o.TEnumType}}),Object.defineProperty(e,"TEnumLiteral",{enumerable:!0,get:function(){return o.TEnumLiteral}}),Object.defineProperty(e,"TFunc",{enumerable:!0,get:function(){return o.TFunc}}),Object.defineProperty(e,"TIface",{enumerable:!0,get:function(){return o.TIface}}),Object.defineProperty(e,"TLiteral",{enumerable:!0,get:function(){return o.TLiteral}}),Object.defineProperty(e,"TName",{enumerable:!0,get:function(){return o.TName}}),Object.defineProperty(e,"TOptional",{enumerable:!0,get:function(){return o.TOptional}}),Object.defineProperty(e,"TParam",{enumerable:!0,get:function(){return o.TParam}}),Object.defineProperty(e,"TParamList",{enumerable:!0,get:function(){return o.TParamList}}),Object.defineProperty(e,"TProp",{enumerable:!0,get:function(){return o.TProp}}),Object.defineProperty(e,"TTuple",{enumerable:!0,get:function(){return o.TTuple}}),Object.defineProperty(e,"TType",{enumerable:!0,get:function(){return o.TType}}),Object.defineProperty(e,"TUnion",{enumerable:!0,get:function(){return o.TUnion}}),Object.defineProperty(e,"TIntersection",{enumerable:!0,get:function(){return o.TIntersection}}),Object.defineProperty(e,"array",{enumerable:!0,get:function(){return o.array}}),Object.defineProperty(e,"enumlit",{enumerable:!0,get:function(){return o.enumlit}}),Object.defineProperty(e,"enumtype",{enumerable:!0,get:function(){return o.enumtype}}),Object.defineProperty(e,"func",{enumerable:!0,get:function(){return o.func}}),Object.defineProperty(e,"iface",{enumerable:!0,get:function(){return o.iface}}),Object.defineProperty(e,"lit",{enumerable:!0,get:function(){return o.lit}}),Object.defineProperty(e,"name",{enumerable:!0,get:function(){return o.name}}),Object.defineProperty(e,"opt",{enumerable:!0,get:function(){return o.opt}}),Object.defineProperty(e,"param",{enumerable:!0,get:function(){return o.param}}),Object.defineProperty(e,"tuple",{enumerable:!0,get:function(){return o.tuple}}),Object.defineProperty(e,"union",{enumerable:!0,get:function(){return o.union}}),Object.defineProperty(e,"intersection",{enumerable:!0,get:function(){return o.intersection}}),Object.defineProperty(e,"BasicType",{enumerable:!0,get:function(){return o.BasicType}});var s=xb();Object.defineProperty(e,"VError",{enumerable:!0,get:function(){return s.VError}}),e.createCheckers=function(){for(var e=[...arguments],t=Object.assign.apply(Object,r([{},i.basicTypes],e)),n={},a=0,o=e;a<o.length;a++)for(var s=o[a],l=0,u=Object.keys(s);l<u.length;l++){var d=u[l];n[d]=new c(t,s[d])}return n};var c=function(){function e(e,t,n){if(n===void 0&&(n=`value`),this.suite=e,this.ttype=t,this._path=n,this.props=new Map,t instanceof i.TIface)for(var r=0,a=t.props;r<a.length;r++){var o=a[r];this.props.set(o.name,o.ttype)}this.checkerPlain=this.ttype.getChecker(e,!1),this.checkerStrict=this.ttype.getChecker(e,!0)}return e.prototype.setReportedPath=function(e){this._path=e},e.prototype.check=function(e){return this._doCheck(this.checkerPlain,e)},e.prototype.test=function(e){return this.checkerPlain(e,new a.NoopContext)},e.prototype.validate=function(e){return this._doValidate(this.checkerPlain,e)},e.prototype.strictCheck=function(e){return this._doCheck(this.checkerStrict,e)},e.prototype.strictTest=function(e){return this.checkerStrict(e,new a.NoopContext)},e.prototype.strictValidate=function(e){return this._doValidate(this.checkerStrict,e)},e.prototype.getProp=function(t){var n=this.props.get(t);if(!n)throw Error(`Type has no property `+t);return new e(this.suite,n,this._path+`.`+t)},e.prototype.methodArgs=function(t){var n=this._getMethod(t);return new e(this.suite,n.paramList)},e.prototype.methodResult=function(t){var n=this._getMethod(t);return new e(this.suite,n.result)},e.prototype.getArgs=function(){if(!(this.ttype instanceof i.TFunc))throw Error(`getArgs() applied to non-function`);return new e(this.suite,this.ttype.paramList)},e.prototype.getResult=function(){if(!(this.ttype instanceof i.TFunc))throw Error(`getResult() applied to non-function`);return new e(this.suite,this.ttype.result)},e.prototype.getType=function(){return this.ttype},e.prototype._doCheck=function(e,t){if(!e(t,new a.NoopContext)){var n=new a.DetailContext;throw e(t,n),n.getError(this._path)}},e.prototype._doValidate=function(e,t){if(e(t,new a.NoopContext))return null;var n=new a.DetailContext;return e(t,n),n.getErrorDetail(this._path)},e.prototype._getMethod=function(e){var t=this.props.get(e);if(!t)throw Error(`Type has no property `+e);if(!(t instanceof i.TFunc))throw Error(`Property `+e+` is not a method`);return t},e}();e.Checker=c}))()),wb={Transform:Cb.union(Cb.lit(`jsx`),Cb.lit(`typescript`),Cb.lit(`flow`),Cb.lit(`imports`),Cb.lit(`react-hot-loader`),Cb.lit(`jest`)),SourceMapOptions:Cb.iface([],{compiledFilename:`string`}),Options:Cb.iface([],{transforms:Cb.array(`Transform`),disableESTransforms:Cb.opt(`boolean`),jsxRuntime:Cb.opt(Cb.union(Cb.lit(`classic`),Cb.lit(`automatic`),Cb.lit(`preserve`))),production:Cb.opt(`boolean`),jsxImportSource:Cb.opt(`string`),jsxPragma:Cb.opt(`string`),jsxFragmentPragma:Cb.opt(`string`),keepUnusedImports:Cb.opt(`boolean`),preserveDynamicImport:Cb.opt(`boolean`),injectCreateRequireForImportRequire:Cb.opt(`boolean`),enableLegacyTypeScriptModuleInterop:Cb.opt(`boolean`),enableLegacyBabel5ModuleInterop:Cb.opt(`boolean`),sourceMapOptions:Cb.opt(`SourceMapOptions`),filePath:Cb.opt(`string`)})},{Options:Tb}=(0,Cb.createCheckers)(wb);function Eb(){G(),b7(!1)}function e8(e){G(),i8(e)}function t8(e){Q(),r8(e)}function n8(){Q(),z.tokens[z.tokens.length-1].identifierRole=W.ImportDeclaration}function r8(e){let t;t=z.scopeDepth===0?W.TopLevelDeclaration:e?W.BlockScopedDeclaration:W.FunctionScopedDeclaration,z.tokens[z.tokens.length-1].identifierRole=t}function i8(e){switch(z.type){case F._this:{let e=K(0);G(),q(e);return}case F._yield:case F.name:z.type=F.name,t8(e);return;case F.bracketL:G(),a8(F.bracketR,e,!0);return;case F.braceL:g9(!0,e);return;default:U()}}function a8(e,t,n=!1,r=!1,i=0){let a=!0,o=!1,s=z.tokens.length;for(;!J(e)&&!z.error;)if(a?a=!1:(H(F.comma),z.tokens[z.tokens.length-1].contextId=i,!o&&z.tokens[s].isType&&(z.tokens[z.tokens.length-1].isType=!0,o=!0)),!(n&&Y(F.comma))){if(J(e))break;if(Y(F.ellipsis)){e8(t),s8(),J(F.comma),H(e);break}o8(r,t)}}function o8(e,t){e&&d8([P._public,P._protected,P._private,P._readonly,P._override]),c8(t),s8(),c8(t,!0)}function s8(){R?function(){let e=K(0);J(F.question),Y(F.colon)&&cC(),q(e)}():L&&function(){let e=K(0);J(F.question),bx(),q(e)}()}function c8(e,t=!1){if(t||i8(e),!J(F.eq))return;let n=z.tokens.length-1;b7(),z.tokens[n].rhsEndIndex=z.tokens.length}function l8(){return Y(F.name)}function u8(){let e=z.snapshot();return G(),(Y(F.bracketL)||Y(F.braceL)||Y(F.star)||Y(F.ellipsis)||Y(F.hash)||Y(F.name)||z.type&F.IS_KEYWORD||Y(F.string)||Y(F.num)||Y(F.bigint)||Y(F.decimal))&&!b2()?!0:(z.restoreFromSnapshot(e),!1)}function d8(e){for(;f8(e)!==null;);}function f8(e){if(!Y(F.name))return null;let t=z.contextualKeyword;if(e.indexOf(t)!==-1&&u8()){switch(t){case P._readonly:z.tokens[z.tokens.length-1].type=F._readonly;break;case P._abstract:z.tokens[z.tokens.length-1].type=F._abstract;break;case P._static:z.tokens[z.tokens.length-1].type=F._static;break;case P._public:z.tokens[z.tokens.length-1].type=F._public;break;case P._private:z.tokens[z.tokens.length-1].type=F._private;break;case P._protected:z.tokens[z.tokens.length-1].type=F._protected;break;case P._override:z.tokens[z.tokens.length-1].type=F._override;break;case P._declare:z.tokens[z.tokens.length-1].type=F._declare}return t}return null}function p8(){for(Q();J(F.dot);)Q()}function m8(){p8(),!b2()&&Y(F.lessThan)&&h5()}function h8(){G(),Sx()}function g8(){G()}function _8(){H(F._typeof),Y(F._import)?v8():p8(),!b2()&&Y(F.lessThan)&&h5()}function v8(){H(F._import),H(F.parenL),H(F.string),H(F.parenR),J(F.dot)&&p8(),Y(F.lessThan)&&h5()}function y8(){J(F._const);let e=J(F._in),t=_2(P._out);J(F._const),(e||t)&&!Y(F.name)?z.tokens[z.tokens.length-1].type=F.name:Q(),J(F._extends)&&Cx(),J(F.eq)&&Cx()}function b8(){Y(F.lessThan)&&x8()}function x8(){let e=K(0);for(Y(F.lessThan)||Y(F.typeParameterStart)?G():U();!J(F.greaterThan)&&!z.error;)y8(),J(F.comma);q(e)}function S8(e){let t=e===F.arrow;b8(),H(F.parenL),z.scopeDepth++,a8(F.parenR,!1),z.scopeDepth--,(t||Y(e))&&yx(e)}function C8(){J(F.comma)||C2()}function w8(){S8(F.colon),C8()}function T8(){let e=z.snapshot();G();let t=J(F.name)&&Y(F.colon);return z.restoreFromSnapshot(e),t}function E8(){if(!(Y(F.bracketL)&&T8()))return!1;let e=K(0);return H(F.bracketL),Q(),Sx(),H(F.bracketR),bx(),C8(),q(e),!0}function ex(e){J(F.question),!e&&(Y(F.parenL)||Y(F.lessThan))?(S8(F.colon),C8()):(bx(),C8())}function tx(){if(Y(F.parenL)||Y(F.lessThan)){w8();return}if(Y(F._new)){G(),Y(F.parenL)||Y(F.lessThan)?w8():ex(!1);return}let e=!!f8([P._readonly]);E8()||((V(P._get)||V(P._set))&&u8(),b9(-1),ex(e))}function nx(){rx()}function rx(){for(H(F.braceL);!J(F.braceR)&&!z.error;)tx()}function ix(){let e=z.snapshot(),t=ax();return z.restoreFromSnapshot(e),t}function ax(){return G(),J(F.plus)||J(F.minus)?V(P._readonly):(V(P._readonly)&&G(),!Y(F.bracketL)||(G(),!l8())?!1:(G(),Y(F._in)))}function ox(){H(F.braceL),Y(F.plus)||Y(F.minus)?(G(),v2(P._readonly)):_2(P._readonly),H(F.bracketL),Q(),H(F._in),Cx(),_2(P._as)&&Cx(),H(F.bracketR),Y(F.plus)||Y(F.minus)?(G(),H(F.question)):J(F.question),J(F.colon)&&Cx(),C2(),H(F.braceR)}function sx(){for(H(F.bracketL);!J(F.bracketR)&&!z.error;)cx(),J(F.comma)}function cx(){J(F.ellipsis)?Cx():(Cx(),J(F.question)),J(F.colon)&&Cx()}function lx(){H(F.parenL),Cx(),H(F.parenR)}function ux(){for(p4(),p4();!Y(F.backQuote)&&!z.error;)H(F.dollarBraceL),Cx(),p4(),p4();G()}var dx;{let e=dx||={};e[e.TSFunctionType=0]=`TSFunctionType`,e[e.TSConstructorType=1]=`TSConstructorType`,e[e.TSAbstractConstructorType=2]=`TSAbstractConstructorType`}function fx(e){e===dx.TSAbstractConstructorType&&v2(P._abstract),(e===dx.TSConstructorType||e===dx.TSAbstractConstructorType)&&H(F._new);let t=z.inDisallowConditionalTypesContext;z.inDisallowConditionalTypesContext=!1,S8(F.arrow),z.inDisallowConditionalTypesContext=t}function px(){switch(z.type){case F.name:m8();return;case F._void:case F._null:G();return;case F.string:case F.num:case F.bigint:case F.decimal:case F._true:case F._false:l9();return;case F.minus:G(),l9();return;case F._this:g8(),V(P._is)&&!b2()&&h8();return;case F._typeof:_8();return;case F._import:v8();return;case F.braceL:ix()?ox():nx();return;case F.bracketL:sx();return;case F.parenL:lx();return;case F.backQuote:ux();return;default:if(z.type&F.IS_KEYWORD){G(),z.tokens[z.tokens.length-1].type=F.name;return}}U()}function mx(){if(v2(P._infer),Q(),Y(F._extends)){let e=z.snapshot();H(F._extends);let t=z.inDisallowConditionalTypesContext;z.inDisallowConditionalTypesContext=!0,Cx(),z.inDisallowConditionalTypesContext=t,(z.error||!z.inDisallowConditionalTypesContext&&Y(F.question))&&z.restoreFromSnapshot(e)}}function hx(){if(V(P._keyof)||V(P._unique)||V(P._readonly))G(),hx();else if(V(P._infer))mx();else{let e=z.inDisallowConditionalTypesContext;z.inDisallowConditionalTypesContext=!1,function(){for(px();!b2()&&J(F.bracketL);)J(F.bracketR)||(Cx(),H(F.bracketR))}(),z.inDisallowConditionalTypesContext=e}}function gx(){if(J(F.bitwiseAND),hx(),Y(F.bitwiseAND))for(;J(F.bitwiseAND);)hx()}function _x(){if(Y(F.name)||Y(F._this))return G(),!0;if(Y(F.braceL)||Y(F.bracketL)){let e=1;for(G();e>0&&!z.error;)Y(F.braceL)||Y(F.bracketL)?e++:(Y(F.braceR)||Y(F.bracketR))&&e--,G();return!0}return!1}function vx(){return G(),!!(Y(F.parenR)||Y(F.ellipsis)||_x()&&(Y(F.colon)||Y(F.comma)||Y(F.question)||Y(F.eq)||Y(F.parenR)&&(G(),Y(F.arrow))))}function yx(e){let t=K(0);H(e),xx()||Cx(),q(t)}function bx(){Y(F.colon)&&Sx()}function xx(){let e=z.snapshot();return V(P._asserts)?(G(),_2(P._is)?(Cx(),!0):l8()||Y(F._this)?(G(),_2(P._is)&&Cx(),!0):(z.restoreFromSnapshot(e),!1)):l8()||Y(F._this)?(G(),V(P._is)&&!b2()?(G(),Cx(),!0):(z.restoreFromSnapshot(e),!1)):!1}function Sx(){let e=K(0);H(F.colon),Cx(),q(e)}function Cx(){if(wx(),z.inDisallowConditionalTypesContext||b2()||!J(F._extends))return;let e=z.inDisallowConditionalTypesContext;z.inDisallowConditionalTypesContext=!0,wx(),z.inDisallowConditionalTypesContext=e,H(F.question),Cx(),H(F.colon),Cx()}function wx(){Y(F.lessThan)||Y(F.parenL)&&function(){let e=z.snapshot(),t=vx();return z.restoreFromSnapshot(e),t}()?fx(dx.TSFunctionType):Y(F._new)?fx(dx.TSConstructorType):V(P._abstract)&&g4()===F._new?fx(dx.TSAbstractConstructorType):function(){if(J(F.bitwiseOR),gx(),Y(F.bitwiseOR))for(;J(F.bitwiseOR);)gx()}()}function Tx(){if(J(F.jsxTagStart)){z.tokens[z.tokens.length-1].type=F.typeParameterStart;let e=K(1);for(;!Y(F.greaterThan)&&!z.error;)Cx(),J(F.comma);h7(),q(e)}}function Ex(){for(;!Y(F.braceL)&&!z.error;)e5(),J(F.comma)}function e5(){p8(),Y(F.lessThan)&&h5()}function t5(){t8(!1),b8(),J(F._extends)&&Ex(),rx()}function n5(){t8(!1),b8(),H(F.eq),Cx(),C2()}function r5(){if(Y(F.string)?l9():Q(),J(F.eq)){let e=z.tokens.length-1;b7(),z.tokens[e].rhsEndIndex=z.tokens.length}}function i5(){for(t8(!1),H(F.braceL);!J(F.braceR)&&!z.error;)r5(),J(F.comma)}function a5(){H(F.braceL),bw(F.braceR)}function o5(){t8(!1),J(F.dot)?o5():a5()}function s5(){V(P._global)?Q():Y(F.string)?o9():U(),Y(F.braceL)?a5():C2()}function c5(){n8(),H(F.eq),V(P._require)&&g4()===F.parenL?(v2(P._require),H(F.parenL),Y(F.string)||U(),l9(),H(F.parenR)):p8(),C2()}function l5(){if(S2())return!1;switch(z.type){case F._function:{let e=K(1);return G(),Tw(z.start,!0),q(e),!0}case F._class:{let e=K(1);return eT(!0,!1),q(e),!0}case F._const:if(Y(F._const)&&g2(P._enum)){let e=K(1);return H(F._const),v2(P._enum),z.tokens[z.tokens.length-1].type=F._enum,i5(),q(e),!0}case F._var:case F._let:{let e=K(1);return gw(z.type!==F._var),q(e),!0}case F.name:{let e=K(1),t=z.contextualKeyword,n=!1;return t===P._global?(s5(),n=!0):n=f5(t,!0),q(e),n}default:return!1}}function u5(){return f5(z.contextualKeyword,!0)}function d5(e){switch(e){case P._declare:{let e=z.tokens.length-1;if(l5())return z.tokens[e].type=F._declare,!0;break}case P._global:if(Y(F.braceL))return a5(),!0;break;default:return f5(e,!1)}return!1}function f5(e,t){switch(e){case P._abstract:if(p5(t)&&Y(F._class))return z.tokens[z.tokens.length-1].type=F._abstract,eT(!0,!1),!0;break;case P._enum:if(p5(t)&&Y(F.name))return z.tokens[z.tokens.length-1].type=F._enum,i5(),!0;break;case P._interface:if(p5(t)&&Y(F.name)){let e=K(t?2:1);return t5(),q(e),!0}break;case P._module:if(p5(t)){if(Y(F.string)){let e=K(t?2:1);return s5(),q(e),!0}if(Y(F.name)){let e=K(t?2:1);return o5(),q(e),!0}}break;case P._namespace:if(p5(t)&&Y(F.name)){let e=K(t?2:1);return o5(),q(e),!0}break;case P._type:if(p5(t)&&Y(F.name)){let e=K(t?2:1);return n5(),q(e),!0}}return!1}function p5(e){return e?(G(),!0):!S2()}function m5(){z.type===F.bitShiftL&&(--z.pos,X(F.lessThan)),h5()}function h5(){let e=K(0);for(H(F.lessThan);!Y(F.greaterThan)&&!z.error;)Cx(),J(F.comma);e?(H(F.greaterThan),q(e)):(q(e),s3(),H(F.greaterThan),z.tokens[z.tokens.length-1].isType=!0)}function g5(){if(Y(F.name))switch(z.contextualKeyword){case P._abstract:case P._declare:case P._enum:case P._interface:case P._module:case P._namespace:case P._type:return!0}return!1}function _5(e,t){if(Y(F.colon)&&yx(F.colon),!Y(F.braceL)&&S2()){let t=z.tokens.length-1;for(;t>=0&&(z.tokens[t].start>=e||z.tokens[t].type===F._default||z.tokens[t].type===F._export);)z.tokens[t].isType=!0,t--}else w9(!1,t)}function v5(e,t,n){if(!b2()&&J(F.bang))z.tokens[z.tokens.length-1].type=F.nonNullAssertion;else{if(Y(F.lessThan)||Y(F.bitShiftL)){let n=z.snapshot();if(!t&&r9()&&function(){let e=z.snapshot();return x8(),Ew(),Y(F.colon)&&yx(F.colon),H(F.arrow),z.error?(z.restoreFromSnapshot(e),!1):(w9(!0),!0)}())return;if(m5(),!t&&J(F.parenL)?(z.tokens[z.tokens.length-1].subscriptStartIndex=e,i9()):Y(F.backQuote)?h9():(z.type===F.greaterThan||z.type!==F.parenL&&z.type&F.IS_EXPRESSION_START&&!b2())&&U(),z.error)z.restoreFromSnapshot(n);else return}else!t&&Y(F.questionDot)&&g4()===F.lessThan&&(G(),z.tokens[e].isOptionalChainStart=!0,z.tokens[z.tokens.length-1].subscriptStartIndex=e,h5(),H(F.parenL),i9());n9(e,t,n)}}function y5(){if(J(F._import))return V(P._type)&&g4()!==F.eq&&v2(P._type),c5(),!0;if(J(F.eq))return y7(),C2(),!0;if(_2(P._as))return v2(P._namespace),Q(),C2(),!0;if(V(P._type)){let e=g4();(e===F.braceL||e===F.star)&&G()}return!1}function b5(){Q(),Y(F.comma)||Y(F.braceR)?z.tokens[z.tokens.length-1].identifierRole=W.ImportDeclaration:(Q(),Y(F.comma)||Y(F.braceR)?(z.tokens[z.tokens.length-1].identifierRole=W.ImportDeclaration,z.tokens[z.tokens.length-2].isType=!0,z.tokens[z.tokens.length-1].isType=!0):(Q(),Y(F.comma)||Y(F.braceR)?(z.tokens[z.tokens.length-3].identifierRole=W.ImportAccess,z.tokens[z.tokens.length-1].identifierRole=W.ImportDeclaration):(Q(),z.tokens[z.tokens.length-3].identifierRole=W.ImportAccess,z.tokens[z.tokens.length-1].identifierRole=W.ImportDeclaration,z.tokens[z.tokens.length-4].isType=!0,z.tokens[z.tokens.length-3].isType=!0,z.tokens[z.tokens.length-2].isType=!0,z.tokens[z.tokens.length-1].isType=!0)))}function x5(){Q(),Y(F.comma)||Y(F.braceR)?z.tokens[z.tokens.length-1].identifierRole=W.ExportAccess:(Q(),Y(F.comma)||Y(F.braceR)?(z.tokens[z.tokens.length-1].identifierRole=W.ExportAccess,z.tokens[z.tokens.length-2].isType=!0,z.tokens[z.tokens.length-1].isType=!0):(Q(),Y(F.comma)||Y(F.braceR)?z.tokens[z.tokens.length-3].identifierRole=W.ExportAccess:(Q(),z.tokens[z.tokens.length-3].identifierRole=W.ExportAccess,z.tokens[z.tokens.length-4].isType=!0,z.tokens[z.tokens.length-3].isType=!0,z.tokens[z.tokens.length-2].isType=!0,z.tokens[z.tokens.length-1].isType=!0)))}function S5(){if(V(P._abstract)&&g4()===F._class)return z.type=F._abstract,G(),eT(!0,!0),!0;if(V(P._interface)){let e=K(2);return f5(P._interface,!0),q(e),!0}return!1}function C5(){if(z.type===F._const){let e=v4();if(e.type===F.name&&e.contextualKeyword===P._enum)return H(F._const),v2(P._enum),z.tokens[z.tokens.length-1].type=F._enum,i5(),!0}return!1}function w5(e){let t=z.tokens.length;d8([P._abstract,P._readonly,P._declare,P._static,P._override]);let n=z.tokens.length;if(E8()){let r=e?t-1:t;for(let e=r;e<n;e++)z.tokens[e].isType=!0;return!0}return!1}function T5(){let e=_2(P._declare);e&&(z.tokens[z.tokens.length-1].type=F._declare);let t=!1;if(Y(F.name)){if(e){let e=K(2);t=u5(),q(e)}else t=u5()}if(!t){if(e){let e=K(2);ew(!0),q(e)}else ew(!0)}}function E5(e){if(e&&(Y(F.lessThan)||Y(F.bitShiftL))&&m5(),_2(P._implements)){z.tokens[z.tokens.length-1].type=F._implements;let e=K(1);Ex(),q(e)}}function e7(e,t){if(!Y(F.lessThan))return x7(e,t);let n=z.snapshot(),r=x7(e,t);if(z.error)z.restoreFromSnapshot(n);else return r;return z.type=F.typeParameterStart,x8(),(r=x7(e,t))||U(),r}function t7(e,t){if(!Y(F.lessThan))return x7(e,t);let n=z.snapshot();x8();let r=x7(e,t);if(r||U(),z.error)z.restoreFromSnapshot(n);else return r;return x7(e,t)}function n7(){if(Y(F.colon)){let e=z.snapshot();yx(F.colon),y2()&&U(),Y(F.arrow)||U(),z.error&&z.restoreFromSnapshot(e)}return J(F.arrow)}function r7(){let e=!1,t=!1;for(;;){if(z.pos>=B.length){U(`Unterminated JSX contents`);return}let n=B.charCodeAt(z.pos);if(n===I.lessThan||n===I.leftCurlyBrace){if(z.pos===z.start){if(n===I.lessThan){z.pos++,X(F.jsxTagStart);return}u3(n);return}X(e&&!t?F.jsxEmptyText:F.jsxText);return}n===I.lineFeed?e=!0:n!==I.space&&n!==I.carriageReturn&&n!==I.tab&&(t=!0),z.pos++}}function i7(e){for(z.pos++;;){if(z.pos>=B.length){U(`Unterminated string constant`);return}if(B.charCodeAt(z.pos)===e){z.pos++;break}z.pos++}X(F.string)}function a7(){let e;do{if(z.pos>B.length){U(`Unexpectedly reached the end of input.`);return}e=B.charCodeAt(++z.pos)}while(t4[e]||e===I.dash);X(F.jsxName)}function o7(){h7()}function s7(e){o7(),J(F.colon)?o7():z.tokens[z.tokens.length-1].identifierRole=e}function c7(){let e=z.tokens.length;s7(W.Access);let t=!1;for(;Y(F.dot);)t=!0,h7(),o7();if(!t){let t=z.tokens[e],n=B.charCodeAt(t.start);n>=I.lowercaseA&&n<=I.lowercaseZ&&(t.identifierRole=null)}}function l7(){switch(z.type){case F.braceL:G(),y7(),h7();return;case F.jsxTagStart:m7(),h7();return;case F.string:h7();return;default:U(`JSX value should be either an expression or a quoted JSX text`)}}function u7(){H(F.ellipsis),y7()}function d7(e){if(Y(F.jsxTagEnd))return!1;c7(),L&&Tx();let t=!1;for(;!Y(F.slash)&&!Y(F.jsxTagEnd)&&!z.error;)J(F.braceL)?(t=!0,H(F.ellipsis),b7(),h7()):(t&&z.end-z.start===3&&B.charCodeAt(z.start)===I.lowercaseK&&B.charCodeAt(z.start+1)===I.lowercaseE&&B.charCodeAt(z.start+2)===I.lowercaseY&&(z.tokens[e].jsxRole=a4.KeyAfterPropSpread),s7(W.ObjectKey),Y(F.eq)&&(h7(),l7()));let n=Y(F.slash);return n&&h7(),n}function f7(){Y(F.jsxTagEnd)||c7()}function p7(){let e=z.tokens.length-1;z.tokens[e].jsxRole=a4.NoChildren;let t=0;if(!d7(e))for(g7();;)switch(z.type){case F.jsxTagStart:if(h7(),Y(F.slash)){h7(),f7(),z.tokens[e].jsxRole!==a4.KeyAfterPropSpread&&(t===1?z.tokens[e].jsxRole=a4.OneChild:t>1&&(z.tokens[e].jsxRole=a4.StaticChildren));return}t++,p7(),g7();break;case F.jsxText:t++,g7();break;case F.jsxEmptyText:g7();break;case F.braceL:G(),Y(F.ellipsis)?(u7(),g7(),t+=2):(Y(F.braceR)||(t++,y7()),g7());break;default:U();return}}function m7(){h7(),p7()}function h7(){z.tokens.push(new f4),T4(),z.start=z.pos;let e=B.charCodeAt(z.pos);if(n4[e])a7();else if(e===I.quotationMark||e===I.apostrophe)i7(e);else switch(++z.pos,e){case I.greaterThan:X(F.jsxTagEnd);break;case I.lessThan:X(F.jsxTagStart);break;case I.slash:X(F.slash);break;case I.equalsTo:X(F.eq);break;case I.leftCurlyBrace:X(F.braceL);break;case I.dot:X(F.dot);break;case I.colon:X(F.colon);break;default:U()}}function g7(){z.tokens.push(new f4),z.start=z.pos,r7()}function _7(e){if(Y(F.question)){let e=g4();if(e===F.colon||e===F.comma||e===F.parenR)return}S7(e)}var v7=class{constructor(e){this.stop=e}};function y7(e=!1){if(b7(e),Y(F.comma))for(;J(F.comma);)b7(e)}function b7(e=!1,t=!1){return L?function(e,t){return l2?e7(e,t):t7(e,t)}(e,t):R?SC(e,t):x7(e,t)}function x7(e,t){if(Y(F._yield))return G(),!Y(F.semi)&&!y2()&&(J(F.star),b7()),!1;(Y(F.parenL)||Y(F.name)||Y(F._yield))&&(z.potentialArrowAt=z.start);let n=function(e){let t=z.tokens.length;return w7()?!0:(C7(t,-1,e),!1)}(e)?!0:(function(e){L||R?_7(e):S7(e)}(e),!1);return t&&p9(),z.type&F.IS_ASSIGN?(G(),b7(e),!1):n}function S7(e){J(F.question)&&(b7(),H(F.colon),b7(e))}function C7(e,t,n){if(L&&(F._in&F.PRECEDENCE_MASK)>t&&!b2()&&(_2(P._as)||_2(P._satisfies))){let r=K(1);Cx(),q(r),s3(),C7(e,t,n);return}let r=z.type&F.PRECEDENCE_MASK;if(r>0&&(!n||!Y(F._in))&&r>t){let i=z.type;G(),i===F.nullishCoalescing&&(z.tokens[z.tokens.length-1].nullishStartIndex=e);let a=z.tokens.length;w7(),C7(a,i&F.IS_RIGHT_ASSOCIATIVE?r-1:r,n),i===F.nullishCoalescing&&(z.tokens[e].numNullishCoalesceStarts++,z.tokens[z.tokens.length-1].numNullishCoalesceEnds++),C7(e,t,n)}}function w7(){if(L&&!l2&&J(F.lessThan))return function(){let e=K(1);Cx(),H(F.greaterThan),q(e),w7()}(),!1;if(V(P._module)&&x4()===I.leftCurlyBrace&&!x2())return v2(P._module),H(F.braceL),bw(F.braceR),!1;if(z.type&F.IS_PREFIX)return G(),w7(),!1;if(T7())return!0;for(;z.type&F.IS_POSTFIX&&!y2();)z.type===F.preIncDec&&(z.type=F.postIncDec),G();return!1}function T7(){let e=z.tokens.length;return o9()?!0:(E7(e),z.tokens.length>e&&z.tokens[e].isOptionalChainStart&&(z.tokens[z.tokens.length-1].isOptionalChainEnd=!0),!1)}function E7(e,t=!1){R?wC(e,t):e9(e,t)}function e9(e,t=!1){let n=new v7(!1);do t9(e,t,n);while(!n.stop&&!z.error)}function t9(e,t,n){L?v5(e,t,n):R?dC(e,t,n):n9(e,t,n)}function n9(e,t,n){if(!t&&J(F.doubleColon))a9(),n.stop=!0,E7(e,t);else if(Y(F.questionDot)){if(z.tokens[e].isOptionalChainStart=!0,t&&g4()===F.parenL){n.stop=!0;return}G(),z.tokens[z.tokens.length-1].subscriptStartIndex=e,J(F.bracketL)?(y7(),H(F.bracketR)):J(F.parenL)?i9():s9()}else if(J(F.dot))z.tokens[z.tokens.length-1].subscriptStartIndex=e,s9();else if(J(F.bracketL))z.tokens[z.tokens.length-1].subscriptStartIndex=e,y7(),H(F.bracketR);else if(!t&&Y(F.parenL)){if(r9()){let t=z.snapshot(),r=z.tokens.length;G(),z.tokens[z.tokens.length-1].subscriptStartIndex=e;let i=d2();z.tokens[z.tokens.length-1].contextId=i,i9(),z.tokens[z.tokens.length-1].contextId=i,(Y(F.colon)||Y(F.arrow))&&(z.restoreFromSnapshot(t),n.stop=!0,z.scopeDepth++,Ew(),function(e){L?Y(F.colon)&&Sx():R&&xC(),H(F.arrow),S9(e)}(r))}else{G(),z.tokens[z.tokens.length-1].subscriptStartIndex=e;let t=d2();z.tokens[z.tokens.length-1].contextId=t,i9(),z.tokens[z.tokens.length-1].contextId=t}}else Y(F.backQuote)?h9():n.stop=!0}function r9(){return z.tokens[z.tokens.length-1].contextualKeyword===P._async&&!y2()}function i9(){let e=!0;for(;!J(F.parenR)&&!z.error;){if(e)e=!1;else if(H(F.comma),J(F.parenR))break;E9(!1)}}function a9(){let e=z.tokens.length;o9(),E7(e,!0)}function o9(){if(J(F.modulo))return Q(),!1;if(Y(F.jsxText)||Y(F.jsxEmptyText))return l9(),!1;if(Y(F.lessThan)&&l2)return z.type=F.jsxTagStart,m7(),G(),!1;let e=z.potentialArrowAt===z.start;switch(z.type){case F.slash:case F.assign:m4();case F._super:case F._this:case F.regexp:case F.num:case F.bigint:case F.decimal:case F.string:case F._null:case F._true:case F._false:return G(),!1;case F._import:return G(),Y(F.dot)&&(z.tokens[z.tokens.length-1].type=F.name,G(),Q()),!1;case F.name:{let t=z.tokens.length,n=z.start,r=z.contextualKeyword;return Q(),r===P._await?(eS(),!1):r===P._async&&Y(F._function)&&!y2()?(G(),Tw(n,!1),!1):e&&r===P._async&&!y2()&&Y(F.name)?(z.scopeDepth++,t8(!1),H(F.arrow),S9(t),!0):Y(F._do)&&!y2()?(G(),yw(),!1):e&&!y2()&&Y(F.arrow)?(z.scopeDepth++,r8(!1),H(F.arrow),S9(t),!0):(z.tokens[z.tokens.length-1].identifierRole=W.Access,!1)}case F._do:return G(),yw(),!1;case F.parenL:return d9(e);case F.bracketL:return G(),T9(F.bracketR,!0),!1;case F.braceL:return g9(!1,!1),!1;case F._function:return c9(),!1;case F.at:rw();case F._class:return eT(!1),!1;case F._new:return m9(),!1;case F.backQuote:return h9(),!1;case F.doubleColon:return G(),a9(),!1;case F.hash:{let e=x4();return n4[e]||e===I.backslash?s9():G(),!1}default:return U(),!1}}function s9(){J(F.hash),Q()}function c9(){let e=z.start;Q(),J(F.dot)&&Q(),Tw(e,!1)}function l9(){G()}function u9(){H(F.parenL),y7(),H(F.parenR)}function d9(e){let t=z.snapshot(),n=z.tokens.length;H(F.parenL);let r=!0;for(;!Y(F.parenR)&&!z.error;){if(r)r=!1;else if(H(F.comma),Y(F.parenR))break;if(Y(F.ellipsis)){e8(!1),p9();break}b7(!1,!0)}return H(F.parenR),e&&(Y(F.colon)||!y2())&&f9()?(z.restoreFromSnapshot(t),z.scopeDepth++,Ew(),f9(),S9(n),!z.error||(z.restoreFromSnapshot(t),d9(!1),!1)):!1}function f9(){return L?n7():R?CC():J(F.arrow)}function p9(){(L||R)&&(h4(F.question),Y(F.colon)&&(L?Sx():R&&cC()))}function m9(){H(F._new),J(F.dot)?Q():(a9(),J(F.questionDot),R&&fC(),J(F.parenL)&&T9(F.parenR))}function h9(){for(p4(),p4();!Y(F.backQuote)&&!z.error;)H(F.dollarBraceL),y7(),p4(),p4();G()}function g9(e,t){let n=d2(),r=!0;for(G(),z.tokens[z.tokens.length-1].contextId=n;!J(F.braceR)&&!z.error;){if(r)r=!1;else if(H(F.comma),J(F.braceR))break;let i=!1;if(Y(F.ellipsis)){let n=z.tokens.length;if(Eb(),e&&(z.tokens.length===n+2&&r8(t),J(F.braceR)))break}else e||(i=J(F.star)),!e&&V(P._async)?(i&&U(),Q(),Y(F.colon)||Y(F.parenL)||Y(F.braceR)||Y(F.eq)||Y(F.comma)||(Y(F.star)&&(G(),i=!0),b9(n))):b9(n),y9(e,t,n)}z.tokens[z.tokens.length-1].contextId=n}function _9(e,t){let n=z.start;return Y(F.parenL)?(e&&U(),x9(n,!1),!0):!e&&(Y(F.string)||Y(F.num)||Y(F.bracketL)||Y(F.name)||z.type&F.IS_KEYWORD)?(b9(t),x9(n,!1),!0):!1}function v9(e,t){if(J(F.colon)){e?c8(t):b7(!1);return}let n;n=e?z.scopeDepth===0?W.ObjectShorthandTopLevelDeclaration:t?W.ObjectShorthandBlockScopedDeclaration:W.ObjectShorthandFunctionScopedDeclaration:W.ObjectShorthand,z.tokens[z.tokens.length-1].identifierRole=n,c8(t,!0)}function y9(e,t,n){L?b8():R&&Y(F.lessThan)&&(pS(),Y(F.parenL)||U()),_9(e,n)||v9(e,t)}function b9(e){R&&uC(),J(F.bracketL)?(z.tokens[z.tokens.length-1].contextId=e,b7(),H(F.bracketR),z.tokens[z.tokens.length-1].contextId=e):(Y(F.num)||Y(F.string)||Y(F.bigint)||Y(F.decimal)?o9():s9(),z.tokens[z.tokens.length-1].identifierRole=W.ObjectKey,z.tokens[z.tokens.length-1].contextId=e)}function x9(e,t){let n=d2();z.scopeDepth++;let r=z.tokens.length;Ew(t,n),C9(e,n);let i=z.tokens.length;z.scopes.push(new o2(r,i,!0)),z.scopeDepth--}function S9(e){w9(!0);let t=z.tokens.length;z.scopes.push(new o2(e,t,!0)),z.scopeDepth--}function C9(e,t=0){L?_5(e,t):R?function(e){Y(F.colon)&&rS(),w9(!1,e)}(t):w9(!1,t)}function w9(e,t=0){e&&!Y(F.braceL)?b7():yw(!0,t)}function T9(e,t=!1){let n=!0;for(;!J(e)&&!z.error;){if(n)n=!1;else if(H(F.comma),J(e))break;E9(t)}}function E9(e){e&&Y(F.comma)||(Y(F.ellipsis)?(Eb(),p9()):Y(F.question)?G():b7(!1,!0))}function Q(){G(),z.tokens[z.tokens.length-1].type=F.name}function eS(){w7()}function tS(e){let t=K(0);H(e||F.colon),sC(),q(t)}function nS(){H(F.modulo),v2(P._checks),J(F.parenL)&&(y7(),H(F.parenR))}function rS(){let e=K(0);H(F.colon),Y(F.modulo)?nS():(sC(),Y(F.modulo)&&nS()),q(e)}function iS(){Y(F._class)?(G(),oS(!0)):Y(F._function)?(G(),Q(),Y(F.lessThan)&&pS(),H(F.parenL),nC(),H(F.parenR),rS(),C2()):Y(F._var)?(G(),lC(),C2()):_2(P._module)?J(F.dot)?(v2(P._exports),cC(),C2()):function(){for(Y(F.string)?o9():Q(),H(F.braceL);!Y(F.braceR)&&!z.error;)Y(F._import)?(G(),bT()):U();H(F.braceR)}():V(P._type)?(G(),uS()):V(P._opaque)?(G(),dS(!0)):V(P._interface)?(G(),oS()):Y(F._export)?aS():U()}function aS(){H(F._export),J(F._default)?Y(F._function)||Y(F._class)?iS():(sC(),C2()):Y(F._var)||Y(F._function)||Y(F._class)||V(P._opaque)?iS():Y(F.star)||Y(F.braceL)||V(P._interface)||V(P._type)||V(P._opaque)?uT():U()}function oS(e=!1){if(lS(),Y(F.lessThan)&&pS(),J(F._extends))do sS();while(!e&&J(F.comma));if(V(P._mixins)){G();do sS();while(J(F.comma))}if(V(P._implements)){G();do sS();while(J(F.comma))}xS(e,!1,e)}function sS(){wS(!1),Y(F.lessThan)&&mS()}function cS(){oS()}function lS(){Q()}function uS(){lS(),Y(F.lessThan)&&pS(),tS(F.eq),C2()}function dS(e){v2(P._type),lS(),Y(F.lessThan)&&pS(),Y(F.colon)&&tS(F.colon),e||tS(F.eq),C2()}function fS(){uC(),lC(),J(F.eq)&&sC()}function pS(){let e=K(0);Y(F.lessThan)||Y(F.typeParameterStart)?G():U();do fS(),Y(F.greaterThan)||H(F.comma);while(!Y(F.greaterThan)&&!z.error);H(F.greaterThan),q(e)}function mS(){let e=K(0);for(H(F.lessThan);!Y(F.greaterThan)&&!z.error;)sC(),Y(F.greaterThan)||H(F.comma);H(F.greaterThan),q(e)}function hS(){if(v2(P._interface),J(F._extends))do sS();while(J(F.comma));xS(!1,!1,!1)}function gS(){Y(F.num)||Y(F.string)?o9():Q()}function _S(){g4()===F.colon?(gS(),tS()):sC(),H(F.bracketR),tS()}function vS(){gS(),H(F.bracketR),H(F.bracketR),Y(F.lessThan)||Y(F.parenL)?yS():(J(F.question),tS())}function yS(){for(Y(F.lessThan)&&pS(),H(F.parenL);!Y(F.parenR)&&!Y(F.ellipsis)&&!z.error;)tC(),Y(F.parenR)||H(F.comma);J(F.ellipsis)&&tC(),H(F.parenR),tS()}function bS(){yS()}function xS(e,t,n){let r;for(t&&Y(F.braceBarL)?(H(F.braceBarL),r=F.braceBarR):(H(F.braceL),r=F.braceR);!Y(r)&&!z.error;){if(n&&V(P._proto)){let t=g4();t!==F.colon&&t!==F.question&&(G(),e=!1)}if(e&&V(P._static)){let e=g4();e!==F.colon&&e!==F.question&&G()}if(uC(),J(F.bracketL))J(F.bracketL)?vS():_S();else if(Y(F.parenL)||Y(F.lessThan))bS();else{if(V(P._get)||V(P._set)){let e=g4();(e===F.name||e===F.string||e===F.num)&&G()}SS()}CS()}H(r)}function SS(){if(Y(F.ellipsis)){if(H(F.ellipsis),J(F.comma)||J(F.semi),Y(F.braceR))return;sC()}else gS(),Y(F.lessThan)||Y(F.parenL)?yS():(J(F.question),tS())}function CS(){J(F.semi)||J(F.comma)||Y(F.braceR)||Y(F.braceBarR)||U()}function wS(e){for(e||Q();J(F.dot);)Q()}function TS(){wS(!0),Y(F.lessThan)&&mS()}function ES(){H(F._typeof),rC()}function eC(){for(H(F.bracketL);z.pos<B.length&&!Y(F.bracketR)&&(sC(),!Y(F.bracketR));)H(F.comma);H(F.bracketR)}function tC(){let e=g4();e===F.colon||e===F.question?(Q(),J(F.question),tS()):sC()}function nC(){for(;!Y(F.parenR)&&!Y(F.ellipsis)&&!z.error;)tC(),Y(F.parenR)||H(F.comma);J(F.ellipsis)&&tC()}function rC(){let e=!1,t=z.noAnonFunctionType;switch(z.type){case F.name:if(V(P._interface)){hS();return}Q(),TS();return;case F.braceL:xS(!1,!1,!1);return;case F.braceBarL:xS(!1,!0,!1);return;case F.bracketL:eC();return;case F.lessThan:pS(),H(F.parenL),nC(),H(F.parenR),H(F.arrow),sC();return;case F.parenL:if(G(),!Y(F.parenR)&&!Y(F.ellipsis)){if(Y(F.name)){let t=g4();e=t!==F.question&&t!==F.colon}else e=!0}if(e){if(z.noAnonFunctionType=!1,sC(),z.noAnonFunctionType=t,z.noAnonFunctionType||!(Y(F.comma)||Y(F.parenR)&&g4()===F.arrow)){H(F.parenR);return}J(F.comma)}nC(),H(F.parenR),H(F.arrow),sC();return;case F.minus:G(),l9();return;case F.string:case F.num:case F._true:case F._false:case F._null:case F._this:case F._void:case F.star:G();return;default:if(z.type===F._typeof){ES();return}if(z.type&F.IS_KEYWORD){G(),z.tokens[z.tokens.length-1].type=F.name;return}}U()}function iC(){J(F.question)?iC():function(){for(rC();!y2()&&(Y(F.bracketL)||Y(F.questionDot));)J(F.questionDot),H(F.bracketL),J(F.bracketR)||(sC(),H(F.bracketR))}()}function aC(){iC(),!z.noAnonFunctionType&&J(F.arrow)&&sC()}function oC(){for(J(F.bitwiseAND),aC();J(F.bitwiseAND);)aC()}function sC(){for(J(F.bitwiseOR),oC();J(F.bitwiseOR);)oC()}function cC(){tS()}function lC(){Q(),Y(F.colon)&&cC()}function uC(){(Y(F.plus)||Y(F.minus))&&(G(),z.tokens[z.tokens.length-1].isType=!0)}function dC(e,t,n){if(Y(F.questionDot)&&g4()===F.lessThan){if(t){n.stop=!0;return}G(),mS(),H(F.parenL),i9()}else{if(!t&&Y(F.lessThan)){let e=z.snapshot();if(mS(),H(F.parenL),i9(),z.error)z.restoreFromSnapshot(e);else return}n9(e,t,n)}}function fC(){if(Y(F.lessThan)){let e=z.snapshot();mS(),z.error&&z.restoreFromSnapshot(e)}}function pC(){if(Y(F.name)&&z.contextualKeyword===P._interface){let e=K(0);return G(),cS(),q(e),!0}return V(P._enum)?(TC(),!0):!1}function mC(e){if(e===P._declare){if(Y(F._class)||Y(F.name)||Y(F._function)||Y(F._var)||Y(F._export)){let e=K(1);iS(),q(e)}}else if(Y(F.name)){if(e===P._interface){let e=K(1);cS(),q(e)}else if(e===P._type){let e=K(1);uS(),q(e)}else if(e===P._opaque){let e=K(1);dS(!1),q(e)}}C2()}function hC(){if(V(P._type)){let e=K(1);G(),Y(F.braceL)?(_T(),mT()):uS(),q(e)}else if(V(P._opaque)){let e=K(1);G(),dS(!1),q(e)}else if(V(P._interface)){let e=K(1);G(),cS(),q(e)}else ew(!0)}function gC(){if(_2(P._type)){let e=K(2);hT(),q(e)}else hT()}function _C(e){if(e&&Y(F.lessThan)&&mS(),V(P._implements)){let e=K(0);G(),z.tokens[z.tokens.length-1].type=F._implements;do lS(),Y(F.lessThan)&&mS();while(J(F.comma));q(e)}}function vC(){if(Y(F._typeof)||V(P._type)){let e=v4();(function(e){return(e.type===F.name||!!(e.type&F.IS_KEYWORD))&&e.contextualKeyword!==P._from}(e)||e.type===F.braceL||e.type===F.star)&&G()}}function yC(){let e=z.contextualKeyword===P._type||z.type===F._typeof;e?G():Q(),V(P._as)&&!g2(P._as)?(Q(),e&&!Y(F.name)&&!(z.type&F.IS_KEYWORD)||Q()):(e&&(Y(F.name)||z.type&F.IS_KEYWORD)&&Q(),_2(P._as)&&Q())}function bC(){if(Y(F.lessThan)){let e=K(0);pS(),q(e)}}function xC(){if(Y(F.colon)){let e=z.noAnonFunctionType;z.noAnonFunctionType=!0,cC(),z.noAnonFunctionType=e}}function SC(e,t){if(Y(F.lessThan)){let n=z.snapshot(),r=x7(e,t);if(z.error)z.restoreFromSnapshot(n),z.type=F.typeParameterStart;else return r;let i=K(0);if(pS(),q(i),r=x7(e,t))return!0;U()}return x7(e,t)}function CC(){if(Y(F.colon)){let e=K(0),t=z.snapshot(),n=z.noAnonFunctionType;z.noAnonFunctionType=!0,rS(),z.noAnonFunctionType=n,y2()&&U(),Y(F.arrow)||U(),z.error&&z.restoreFromSnapshot(t),q(e)}return J(F.arrow)}function wC(e,t=!1){if(z.tokens[z.tokens.length-1].contextualKeyword===P._async&&Y(F.lessThan)){let e=z.snapshot();if(function(){z.scopeDepth++;let e=z.tokens.length;return Ew(),f9()?(S9(e),!0):!1}()&&!z.error)return;z.restoreFromSnapshot(e)}e9(e,t)}function TC(){v2(P._enum),z.tokens[z.tokens.length-1].type=F._enum,Q(),_2(P._of)&&G(),H(F.braceL),function(){for(;!Y(F.braceR)&&!z.error&&!J(F.ellipsis);)EC(),Y(F.braceR)||H(F.comma)}(),H(F.braceR)}function EC(){Q(),J(F.eq)&&G()}function ew(e){R&&pC()||(Y(F.at)&&rw(),tw(e))}function tw(e){if(L&&C5())return;let t=z.type;switch(t){case F._break:case F._continue:aw();return;case F._debugger:ow();return;case F._do:sw();return;case F._for:cw();return;case F._function:if(g4()===F.dot)break;e||U(),uw();return;case F._class:e||U(),eT(!0);return;case F._if:dw();return;case F._return:fw();return;case F._switch:pw();return;case F._throw:mw();return;case F._try:hw();return;case F._let:case F._const:e||U();case F._var:gw(t!==F._var);return;case F._while:_w();return;case F.braceL:yw();return;case F.semi:vw();return;case F._export:case F._import:{let e=g4();if(e===F.parenL||e===F.dot)break;G(),t===F._import?bT():uT();return}case F.name:if(z.contextualKeyword===P._async){let e=z.start,t=z.snapshot();if(G(),Y(F._function)&&!y2()){H(F._function),Tw(e,!0);return}z.restoreFromSnapshot(t)}else if(z.contextualKeyword===P._using&&!x2()&&g4()===F.name){gw(!0);return}else if(nw()){v2(P._await),gw(!0);return}}let n=z.tokens.length;y7();let r=null;if(z.tokens.length===n+1){let e=z.tokens[z.tokens.length-1];e.type===F.name&&(r=e.contextualKeyword)}r==null?C2():J(F.colon)?ew(!0):function(e){L?function(e){d5(e)||C2()}(e):R?mC(e):C2()}(r)}function nw(){if(!V(P._await))return!1;let e=z.snapshot();return G(),!V(P._using)||b2()||(G(),!Y(F.name)||b2())?(z.restoreFromSnapshot(e),!1):(z.restoreFromSnapshot(e),!0)}function rw(){for(;Y(F.at);)iw()}function iw(){if(G(),J(F.parenL))y7(),H(F.parenR);else{for(Q();J(F.dot);)Q();L&&(Y(F.lessThan)||Y(F.bitShiftL))&&m5(),J(F.parenL)&&i9()}}function aw(){G(),S2()||(Q(),C2())}function ow(){G(),C2()}function sw(){G(),ew(!1),H(F._while),u9(),J(F.semi)}function cw(){z.scopeDepth++;let e=z.tokens.length;lw();let t=z.tokens.length;z.scopes.push(new o2(e,t,!1)),z.scopeDepth--}function lw(){G();let e=!1;if(V(P._await)&&(e=!0,G()),H(F.parenL),Y(F.semi)){e&&U(),xw();return}let t=nw();if(t||Y(F._var)||Y(F._let)||Y(F._const)||V(P._using)&&!g2(P._of)){if(t&&v2(P._await),G(),Cw(!0,z.type!==F._var),Y(F._in)||V(P._of)){Sw(e);return}xw()}else y7(!0),Y(F._in)||V(P._of)?Sw(e):(e&&U(),xw())}function uw(){let e=z.start;G(),Tw(e,!0)}function dw(){G(),u9(),ew(!1),J(F._else)&&ew(!1)}function fw(){G(),S2()||(y7(),C2())}function pw(){G(),u9(),z.scopeDepth++;let e=z.tokens.length;for(H(F.braceL);!Y(F.braceR)&&!z.error;)if(Y(F._case)||Y(F._default)){let e=Y(F._case);G(),e&&y7(),H(F.colon)}else ew(!0);G();let t=z.tokens.length;z.scopes.push(new o2(e,t,!1)),z.scopeDepth--}function mw(){G(),y7(),C2()}function hw(){if(G(),yw(),Y(F._catch)){G();let e=null;if(Y(F.parenL)&&(z.scopeDepth++,e=z.tokens.length,H(F.parenL),i8(!0),L&&bx(),H(F.parenR)),yw(),e!=null){let t=z.tokens.length;z.scopes.push(new o2(e,t,!1)),z.scopeDepth--}}J(F._finally)&&yw()}function gw(e){G(),Cw(!1,e),C2()}function _w(){G(),u9(),ew(!1)}function vw(){G()}function yw(e=!1,t=0){let n=z.tokens.length;z.scopeDepth++,H(F.braceL),t&&(z.tokens[z.tokens.length-1].contextId=t),bw(F.braceR),t&&(z.tokens[z.tokens.length-1].contextId=t);let r=z.tokens.length;z.scopes.push(new o2(n,r,e)),z.scopeDepth--}function bw(e){for(;!J(e)&&!z.error;)ew(!0)}function xw(){H(F.semi),Y(F.semi)||y7(),H(F.semi),Y(F.parenR)||y7(),H(F.parenR),ew(!1)}function Sw(e){e?_2(P._of):G(),y7(),H(F.parenR),ew(!1)}function Cw(e,t){for(;;){if(ww(t),J(F.eq)){let t=z.tokens.length-1;b7(e),z.tokens[t].rhsEndIndex=z.tokens.length}if(!J(F.comma))break}}function ww(e){i8(e),L?function(){let e=K(0);b2()||J(F.bang),bx(),q(e)}():R&&Y(F.colon)&&cC()}function Tw(e,t,n=!1){Y(F.star)&&G(),t&&!n&&!Y(F.name)&&!Y(F._yield)&&U();let r=null;Y(F.name)&&(t||(r=z.tokens.length,z.scopeDepth++),t8(!1));let i=z.tokens.length;z.scopeDepth++,Ew(),C9(e);let a=z.tokens.length;z.scopes.push(new o2(i,a,!0)),z.scopeDepth--,r!==null&&(z.scopes.push(new o2(r,a,!0)),z.scopeDepth--)}function Ew(e=!1,t=0){L?b8():R&&bC(),H(F.parenL),t&&(z.tokens[z.tokens.length-1].contextId=t),a8(F.parenR,!1,!1,e,t),t&&(z.tokens[z.tokens.length-1].contextId=t)}function eT(e,t=!1){let n=d2();G(),z.tokens[z.tokens.length-1].contextId=n,z.tokens[z.tokens.length-1].isExpression=!e;let r=null;e||(r=z.tokens.length,z.scopeDepth++),lT(e,t),function(){let e=!1;J(F._extends)?(T7(),e=!0):e=!1,L?E5(e):R&&_C(e)}();let i=z.tokens.length;if(function(e){for(H(F.braceL);!J(F.braceR)&&!z.error;)J(F.semi)||(Y(F.at)?iw():rT(z.start,e))}(n),!z.error&&(z.tokens[i].contextId=n,z.tokens[z.tokens.length-1].contextId=n,r!==null)){let e=z.tokens.length;z.scopes.push(new o2(r,e,!1)),z.scopeDepth--}}function tT(){return Y(F.eq)||Y(F.semi)||Y(F.braceR)||Y(F.bang)||Y(F.colon)}function nT(){return Y(F.parenL)||Y(F.lessThan)}function rT(e,t){L&&d8([P._declare,P._public,P._protected,P._private,P._override]);let n=!1;if(Y(F.name)&&z.contextualKeyword===P._static){if(Q(),nT()){aT(e,!1);return}if(tT()){cT();return}if(z.tokens[z.tokens.length-1].type=F._static,n=!0,Y(F.braceL)){z.tokens[z.tokens.length-1].contextId=t,yw();return}}iT(e,n,t)}function iT(e,t,n){if(L&&w5(t))return;if(J(F.star)){oT(n),aT(e,!1);return}oT(n);let r=!1,i=z.tokens[z.tokens.length-1];i.contextualKeyword===P._constructor&&(r=!0),sT(),nT()?aT(e,r):tT()?cT():i.contextualKeyword===P._async&&!S2()?(z.tokens[z.tokens.length-1].type=F._async,Y(F.star)&&G(),oT(n),sT(),aT(e,!1)):(i.contextualKeyword===P._get||i.contextualKeyword===P._set)&&!(S2()&&Y(F.star))?(i.contextualKeyword===P._get?z.tokens[z.tokens.length-1].type=F._get:z.tokens[z.tokens.length-1].type=F._set,oT(n),aT(e,!1)):i.contextualKeyword===P._accessor&&!S2()?(oT(n),cT()):S2()?cT():U()}function aT(e,t){L?b8():R&&Y(F.lessThan)&&pS(),x9(e,t)}function oT(e){b9(e)}function sT(){if(L){let e=K(0);J(F.question),q(e)}}function cT(){if(L?(h4(F.bang),bx()):R&&Y(F.colon)&&cC(),Y(F.eq)){let e=z.tokens.length;G(),b7(),z.tokens[e].rhsEndIndex=z.tokens.length}C2()}function lT(e,t=!1){(!L||e&&!t||!V(P._implements))&&(Y(F.name)&&t8(!0),L?b8():R&&Y(F.lessThan)&&pS())}function uT(){let e=z.tokens.length-1;L&&y5()||((R?Y(F.star)||V(P._type)&&g4()===F.star:Y(F.star))?R?gC():hT():fT()?(Q(),Y(F.comma)&&g4()===F.star?(H(F.comma),H(F.star),v2(P._as),Q()):pT(),mT()):J(F._default)?dT():gT()?L?T5():R?hC():ew(!0):(_T(),mT()),z.tokens[e].rhsEndIndex=z.tokens.length)}function dT(){if(L&&S5()||R&&V(P._enum)&&(TC(),1))return;let e=z.start;J(F._function)?Tw(e,!0,!0):V(P._async)&&g4()===F._function?(_2(P._async),J(F._function),Tw(e,!0,!0)):Y(F._class)?eT(!0,!0):Y(F.at)?(rw(),eT(!0,!0)):(b7(),C2())}function fT(){if(L&&g5()||R&&Y(F.name)&&(z.contextualKeyword===P._type||z.contextualKeyword===P._interface||z.contextualKeyword===P._opaque||z.contextualKeyword===P._enum))return!1;if(Y(F.name))return z.contextualKeyword!==P._async;if(!Y(F._default))return!1;let e=y4(),t=v4(),n=t.type===F.name&&t.contextualKeyword===P._from;if(t.type===F.comma)return!0;if(n){let t=B.charCodeAt(b4(e+4));return t===I.quotationMark||t===I.apostrophe}return!1}function pT(){J(F.comma)&&_T()}function mT(){_2(P._from)&&(o9(),wT()),C2()}function hT(){H(F.star),V(P._as)&&(G(),z.tokens[z.tokens.length-1].type=F._as,Q(),pT()),mT()}function gT(){return L&&g5()||R&&(V(P._type)||V(P._interface)||V(P._opaque)||V(P._enum))||z.type===F._var||z.type===F._const||z.type===F._let||z.type===F._function||z.type===F._class||V(P._async)||Y(F.at)}function _T(){let e=!0;for(H(F.braceL);!J(F.braceR)&&!z.error;){if(e)e=!1;else if(H(F.comma),J(F.braceR))break;vT()}}function vT(){L?x5():(Q(),z.tokens[z.tokens.length-1].identifierRole=W.ExportAccess,_2(P._as)&&Q())}function yT(){let e=z.snapshot();return v2(P._module),_2(P._from)?V(P._from)?(z.restoreFromSnapshot(e),!0):(z.restoreFromSnapshot(e),!1):Y(F.comma)?(z.restoreFromSnapshot(e),!1):(z.restoreFromSnapshot(e),!0)}function bT(){if(L&&Y(F.name)&&g4()===F.eq)c5();else{if(L&&V(P._type)){let e=v4();if(e.type===F.name&&e.contextualKeyword!==P._from){if(v2(P._type),g4()===F.eq){c5();return}}else(e.type===F.star||e.type===F.braceL)&&v2(P._type)}Y(F.string)||(V(P._module)&&yT()&&G(),ST(),v2(P._from)),o9(),wT(),C2()}}function xT(){n8()}function ST(){R&&vC();let e=!0;if(!(Y(F.name)&&(xT(),!J(F.comma)))){if(Y(F.star))G(),v2(P._as),xT();else for(H(F.braceL);!J(F.braceR)&&!z.error;){if(e)e=!1;else if(J(F.colon)&&U(`ES2015 named imports do not destructure. Use another statement for destructuring after the import.`),H(F.comma),J(F.braceR))break;CT()}}}function CT(){L?b5():R?yC():(n8(),V(P._as)&&(z.tokens[z.tokens.length-1].identifierRole=W.ImportAccess,G(),n8()))}function wT(){(Y(F._with)||V(P._assert)&&!b2())&&(G(),g9(!1,!1))}function TT(){return z.pos===0&&B.charCodeAt(0)===I.numberSign&&B.charCodeAt(1)===I.exclamationMark&&w4(2),S4(),function(){if(bw(F.eof),z.scopes.push(new o2(0,z.tokens.length,!0)),z.scopeDepth!==0)throw Error(`Invalid scope depth at end of file: ${z.scopeDepth}`);return new ET(z.tokens,z.scopes)}()}var ET=class{constructor(e,t){this.tokens=e,this.scopes=t}};function eE(e,t,n,r){if(r&&n)throw Error(`Cannot combine flow and typescript plugins.`);h2(e,t,n,r);let i=TT();if(z.error)throw f2(z.error);return i}function tE(e){let t=e.currentIndex(),n=0,r=e.currentToken();do{let i=e.tokens[t];if(i.isOptionalChainStart&&n++,i.isOptionalChainEnd&&n--,n+=i.numNullishCoalesceStarts,n-=i.numNullishCoalesceEnds,i.contextualKeyword===P._await&&i.identifierRole==null&&i.scopeDepth===r.scopeDepth)return!0;t+=1}while(n>0&&t<e.tokens.length);return!1}var nE=class e{__init(){this.resultCode=``}__init2(){this.resultMappings=Array(this.tokens.length)}__init3(){this.tokenIndex=0}constructor(t,n,r,i,a){this.code=t,this.tokens=n,this.isFlowEnabled=r,this.disableESTransforms=i,this.helperManager=a,e.prototype.__init.call(this),e.prototype.__init2.call(this),e.prototype.__init3.call(this)}snapshot(){return{resultCode:this.resultCode,tokenIndex:this.tokenIndex}}restoreToSnapshot(e){this.resultCode=e.resultCode,this.tokenIndex=e.tokenIndex}dangerouslyGetAndRemoveCodeSinceSnapshot(e){let t=this.resultCode.slice(e.resultCode.length);return this.resultCode=e.resultCode,t}reset(){this.resultCode=``,this.resultMappings=Array(this.tokens.length),this.tokenIndex=0}matchesContextualAtIndex(e,t){return this.matches1AtIndex(e,F.name)&&this.tokens[e].contextualKeyword===t}identifierNameAtIndex(e){return this.identifierNameForToken(this.tokens[e])}identifierNameAtRelativeIndex(e){return this.identifierNameForToken(this.tokenAtRelativeIndex(e))}identifierName(){return this.identifierNameForToken(this.currentToken())}identifierNameForToken(e){return this.code.slice(e.start,e.end)}rawCodeForToken(e){return this.code.slice(e.start,e.end)}stringValueAtIndex(e){return this.stringValueForToken(this.tokens[e])}stringValue(){return this.stringValueForToken(this.currentToken())}stringValueForToken(e){return this.code.slice(e.start+1,e.end-1)}matches1AtIndex(e,t){return this.tokens[e].type===t}matches2AtIndex(e,t,n){return this.tokens[e].type===t&&this.tokens[e+1].type===n}matches3AtIndex(e,t,n,r){return this.tokens[e].type===t&&this.tokens[e+1].type===n&&this.tokens[e+2].type===r}matches1(e){return this.tokens[this.tokenIndex].type===e}matches2(e,t){return this.tokens[this.tokenIndex].type===e&&this.tokens[this.tokenIndex+1].type===t}matches3(e,t,n){return this.tokens[this.tokenIndex].type===e&&this.tokens[this.tokenIndex+1].type===t&&this.tokens[this.tokenIndex+2].type===n}matches4(e,t,n,r){return this.tokens[this.tokenIndex].type===e&&this.tokens[this.tokenIndex+1].type===t&&this.tokens[this.tokenIndex+2].type===n&&this.tokens[this.tokenIndex+3].type===r}matches5(e,t,n,r,i){return this.tokens[this.tokenIndex].type===e&&this.tokens[this.tokenIndex+1].type===t&&this.tokens[this.tokenIndex+2].type===n&&this.tokens[this.tokenIndex+3].type===r&&this.tokens[this.tokenIndex+4].type===i}matchesContextual(e){return this.matchesContextualAtIndex(this.tokenIndex,e)}matchesContextIdAndLabel(e,t){return this.matches1(e)&&this.currentToken().contextId===t}previousWhitespaceAndComments(){let e=this.code.slice(this.tokenIndex>0?this.tokens[this.tokenIndex-1].end:0,this.tokenIndex<this.tokens.length?this.tokens[this.tokenIndex].start:this.code.length);return this.isFlowEnabled&&(e=e.replace(/@flow/g,``)),e}replaceToken(e){this.resultCode+=this.previousWhitespaceAndComments(),this.appendTokenPrefix(),this.resultMappings[this.tokenIndex]=this.resultCode.length,this.resultCode+=e,this.appendTokenSuffix(),this.tokenIndex++}replaceTokenTrimmingLeftWhitespace(e){this.resultCode+=this.previousWhitespaceAndComments().replace(/[^\r\n]/g,``),this.appendTokenPrefix(),this.resultMappings[this.tokenIndex]=this.resultCode.length,this.resultCode+=e,this.appendTokenSuffix(),this.tokenIndex++}removeInitialToken(){this.replaceToken(``)}removeToken(){this.replaceTokenTrimmingLeftWhitespace(``)}removeBalancedCode(){let e=0;for(;!this.isAtEnd();){if(this.matches1(F.braceL))e++;else if(this.matches1(F.braceR)){if(e===0)return;e--}this.removeToken()}}copyExpectedToken(e){if(this.tokens[this.tokenIndex].type!==e)throw Error(`Expected token ${e}`);this.copyToken()}copyToken(){this.resultCode+=this.previousWhitespaceAndComments(),this.appendTokenPrefix(),this.resultMappings[this.tokenIndex]=this.resultCode.length,this.resultCode+=this.code.slice(this.tokens[this.tokenIndex].start,this.tokens[this.tokenIndex].end),this.appendTokenSuffix(),this.tokenIndex++}copyTokenWithPrefix(e){this.resultCode+=this.previousWhitespaceAndComments(),this.appendTokenPrefix(),this.resultCode+=e,this.resultMappings[this.tokenIndex]=this.resultCode.length,this.resultCode+=this.code.slice(this.tokens[this.tokenIndex].start,this.tokens[this.tokenIndex].end),this.appendTokenSuffix(),this.tokenIndex++}appendTokenPrefix(){let e=this.currentToken();if((e.numNullishCoalesceStarts||e.isOptionalChainStart)&&(e.isAsyncOperation=tE(this)),!this.disableESTransforms){if(e.numNullishCoalesceStarts)for(let t=0;t<e.numNullishCoalesceStarts;t++)e.isAsyncOperation?(this.resultCode+=`await `,this.resultCode+=this.helperManager.getHelperName(`asyncNullishCoalesce`)):this.resultCode+=this.helperManager.getHelperName(`nullishCoalesce`),this.resultCode+=`(`;e.isOptionalChainStart&&(e.isAsyncOperation&&(this.resultCode+=`await `),this.tokenIndex>0&&this.tokenAtRelativeIndex(-1).type===F._delete?e.isAsyncOperation?this.resultCode+=this.helperManager.getHelperName(`asyncOptionalChainDelete`):this.resultCode+=this.helperManager.getHelperName(`optionalChainDelete`):e.isAsyncOperation?this.resultCode+=this.helperManager.getHelperName(`asyncOptionalChain`):this.resultCode+=this.helperManager.getHelperName(`optionalChain`),this.resultCode+=`([`)}}appendTokenSuffix(){let e=this.currentToken();if(e.isOptionalChainEnd&&!this.disableESTransforms&&(this.resultCode+=`])`),e.numNullishCoalesceEnds&&!this.disableESTransforms)for(let t=0;t<e.numNullishCoalesceEnds;t++)this.resultCode+=`))`}appendCode(e){this.resultCode+=e}currentToken(){return this.tokens[this.tokenIndex]}currentTokenCode(){let e=this.currentToken();return this.code.slice(e.start,e.end)}tokenAtRelativeIndex(e){return this.tokens[this.tokenIndex+e]}currentIndex(){return this.tokenIndex}nextToken(){if(this.tokenIndex===this.tokens.length)throw Error(`Unexpectedly reached end of input.`);this.tokenIndex++}previousToken(){this.tokenIndex--}finish(){if(this.tokenIndex!==this.tokens.length)throw Error(`Tried to finish processing tokens before reaching the end.`);return this.resultCode+=this.previousWhitespaceAndComments(),{code:this.resultCode,mappings:this.resultMappings}}isAtEnd(){return this.tokenIndex===this.tokens.length}};function rE(e,t,n,r){let i=t.snapshot(),a=aE(t),o=[],s=[],c=[],l=null,u=[],d=[],f=t.currentToken().contextId;if(f==null)throw Error(`Expected non-null class context ID on class open-brace.`);for(t.nextToken();!t.matchesContextIdAndLabel(F.braceR,f);)if(t.matchesContextual(P._constructor)&&!t.currentToken().isType)({constructorInitializerStatements:o,constructorInsertPos:l}=oE(t));else if(t.matches1(F.semi))r||d.push({start:t.currentIndex(),end:t.currentIndex()+1}),t.nextToken();else if(t.currentToken().isType)t.nextToken();else{let i=t.currentIndex(),a=!1,p=!1,m=!1;for(;sE(t.currentToken());)t.matches1(F._static)&&(a=!0),t.matches1(F.hash)&&(p=!0),(t.matches1(F._declare)||t.matches1(F._abstract))&&(m=!0),t.nextToken();if(a&&t.matches1(F.braceL)||p){iE(t,f);continue}if(t.matchesContextual(P._constructor)&&!t.currentToken().isType){({constructorInitializerStatements:o,constructorInsertPos:l}=oE(t));continue}let h=t.currentIndex();if(cE(t),t.matches1(F.lessThan)||t.matches1(F.parenL)){iE(t,f);continue}for(;t.currentToken().isType;)t.nextToken();if(t.matches1(F.eq)){let r=t.currentIndex(),i=t.currentToken().rhsEndIndex,o;if(i==null)throw Error(`Expected rhsEndIndex on class field assignment.`);for(t.nextToken();t.currentIndex()<i;)e.processToken();a?(o=n.claimFreeName(`__initStatic`),c.push(o)):(o=n.claimFreeName(`__init`),s.push(o)),u.push({initializerName:o,equalsIndex:r,start:h,end:t.currentIndex()})}else(!r||m)&&d.push({start:i,end:t.currentIndex()})}return t.restoreToSnapshot(i),r?{headerInfo:a,constructorInitializerStatements:o,instanceInitializerNames:[],staticInitializerNames:[],constructorInsertPos:l,fields:[],rangesToRemove:d}:{headerInfo:a,constructorInitializerStatements:o,instanceInitializerNames:s,staticInitializerNames:c,constructorInsertPos:l,fields:u,rangesToRemove:d}}function iE(e,t){for(e.nextToken();e.currentToken().contextId!==t;)e.nextToken();for(;sE(e.tokenAtRelativeIndex(-1));)e.previousToken()}function aE(e){let t=e.currentToken(),n=t.contextId;if(n==null)throw Error(`Expected context ID on class token.`);let r=t.isExpression;if(r==null)throw Error(`Expected isExpression on class token.`);let i=null,a=!1;for(e.nextToken(),e.matches1(F.name)&&(i=e.identifierName());!e.matchesContextIdAndLabel(F.braceL,n);)e.matches1(F._extends)&&!e.currentToken().isType&&(a=!0),e.nextToken();return{isExpression:r,className:i,hasSuperclass:a}}function oE(e){let t=[];e.nextToken();let n=e.currentToken().contextId;if(n==null)throw Error(`Expected context ID on open-paren starting constructor params.`);for(;!e.matchesContextIdAndLabel(F.parenR,n);)if(e.currentToken().contextId===n){if(e.nextToken(),sE(e.currentToken())){for(e.nextToken();sE(e.currentToken());)e.nextToken();let n=e.currentToken();if(n.type!==F.name)throw Error(`Expected identifier after access modifiers in constructor arg.`);let r=e.identifierNameForToken(n);t.push(`this.${r} = ${r}`)}}else e.nextToken();for(e.nextToken();e.currentToken().isType;)e.nextToken();let r=e.currentIndex(),i=!1;for(;!e.matchesContextIdAndLabel(F.braceR,n);){if(!i&&e.matches2(F._super,F.parenL)){e.nextToken();let t=e.currentToken().contextId;if(t==null)throw Error(`Expected a context ID on the super call`);for(;!e.matchesContextIdAndLabel(F.parenR,t);)e.nextToken();r=e.currentIndex(),i=!0}e.nextToken()}return e.nextToken(),{constructorInitializerStatements:t,constructorInsertPos:r}}function sE(e){return[F._async,F._get,F._set,F.plus,F.minus,F._readonly,F._static,F._public,F._private,F._protected,F._override,F._abstract,F.star,F._declare,F.hash].includes(e.type)}function cE(e){if(e.matches1(F.bracketL)){let t=e.currentToken().contextId;if(t==null)throw Error(`Expected class context ID on computed name open bracket.`);for(;!e.matchesContextIdAndLabel(F.bracketR,t);)e.nextToken();e.nextToken()}else e.nextToken()}function lE(e){if(e.removeInitialToken(),e.removeToken(),e.removeToken(),e.removeToken(),e.matches1(F.parenL))e.removeToken(),e.removeToken(),e.removeToken();else for(;e.matches1(F.dot);)e.removeToken(),e.removeToken()}var uE={typeDeclarations:new Set,valueDeclarations:new Set};function dE(e){let t=new Set,n=new Set;for(let r=0;r<e.tokens.length;r++){let i=e.tokens[r];i.type===F.name&&c4(i)&&(i.isType?t.add(e.identifierNameForToken(i)):n.add(e.identifierNameForToken(i)))}return{typeDeclarations:t,valueDeclarations:n}}function fE(e){let t=e.currentIndex();for(;!e.matches1AtIndex(t,F.braceR);)t++;return e.matchesContextualAtIndex(t+1,P._from)&&e.matches1AtIndex(t+2,F.string)}function pE(e){(e.matches2(F._with,F.braceL)||e.matches2(F.name,F.braceL)&&e.matchesContextual(P._assert))&&(e.removeToken(),e.removeToken(),e.removeBalancedCode(),e.removeToken())}function mE(e,t,n,r){if(!e||t)return!1;let i=n.currentToken();if(i.rhsEndIndex==null)throw Error(`Expected non-null rhsEndIndex on export token.`);let a=i.rhsEndIndex-n.currentIndex();if(a!==3&&!(a===4&&n.matches1AtIndex(i.rhsEndIndex-1,F.semi)))return!1;let o=n.tokenAtRelativeIndex(2);if(o.type!==F.name)return!1;let s=n.identifierNameForToken(o);return r.typeDeclarations.has(s)&&!r.valueDeclarations.has(s)}var hE=class e extends C3{__init(){this.hadExport=!1}__init2(){this.hadNamedExport=!1}__init3(){this.hadDefaultExport=!1}constructor(t,n,r,i,a,o,s,c,l,u,d,f){super(),this.rootTransformer=t,this.tokens=n,this.importProcessor=r,this.nameManager=i,this.helperManager=a,this.reactHotLoaderTransformer=o,this.enableLegacyBabel5ModuleInterop=s,this.enableLegacyTypeScriptModuleInterop=c,this.isTypeScriptTransformEnabled=l,this.isFlowTransformEnabled=u,this.preserveDynamicImport=d,this.keepUnusedImports=f,e.prototype.__init.call(this),e.prototype.__init2.call(this),e.prototype.__init3.call(this),this.declarationInfo=l?dE(n):uE}getPrefixCode(){let e=``;return this.hadExport&&(e+=`Object.defineProperty(exports, "__esModule", {value: true});`),e}getSuffixCode(){return this.enableLegacyBabel5ModuleInterop&&this.hadDefaultExport&&!this.hadNamedExport?`
module.exports = exports.default;
`:``}process(){return this.tokens.matches3(F._import,F.name,F.eq)?this.processImportEquals():this.tokens.matches1(F._import)?(this.processImport(),!0):this.tokens.matches2(F._export,F.eq)?(this.tokens.replaceToken(`module.exports`),!0):this.tokens.matches1(F._export)&&!this.tokens.currentToken().isType?(this.hadExport=!0,this.processExport()):this.tokens.matches2(F.name,F.postIncDec)&&this.processPostIncDec()?!0:this.tokens.matches1(F.name)||this.tokens.matches1(F.jsxName)?this.processIdentifier():this.tokens.matches1(F.eq)?this.processAssignment():this.tokens.matches1(F.assign)?this.processComplexAssignment():this.tokens.matches1(F.preIncDec)?this.processPreIncDec():!1}processImportEquals(){let e=this.tokens.identifierNameAtIndex(this.tokens.currentIndex()+1);return this.importProcessor.shouldAutomaticallyElideImportedName(e)?lE(this.tokens):this.tokens.replaceToken(`const`),!0}processImport(){if(this.tokens.matches2(F._import,F.parenL)){if(this.preserveDynamicImport){this.tokens.copyToken();return}let e=this.enableLegacyTypeScriptModuleInterop?``:`${this.helperManager.getHelperName(`interopRequireWildcard`)}(`;this.tokens.replaceToken(`Promise.resolve().then(() => ${e}require`);let t=this.tokens.currentToken().contextId;if(t==null)throw Error(`Expected context ID on dynamic import invocation.`);for(this.tokens.copyToken();!this.tokens.matchesContextIdAndLabel(F.parenR,t);)this.rootTransformer.processToken();this.tokens.replaceToken(e?`)))`:`))`)}else{if(this.removeImportAndDetectIfShouldElide())this.tokens.removeToken();else{let e=this.tokens.stringValue();this.tokens.replaceTokenTrimmingLeftWhitespace(this.importProcessor.claimImportCode(e)),this.tokens.appendCode(this.importProcessor.claimImportCode(e))}pE(this.tokens),this.tokens.matches1(F.semi)&&this.tokens.removeToken()}}removeImportAndDetectIfShouldElide(){if(this.tokens.removeInitialToken(),this.tokens.matchesContextual(P._type)&&!this.tokens.matches1AtIndex(this.tokens.currentIndex()+1,F.comma)&&!this.tokens.matchesContextualAtIndex(this.tokens.currentIndex()+1,P._from))return this.removeRemainingImport(),!0;if(this.tokens.matches1(F.name)||this.tokens.matches1(F.star))return this.removeRemainingImport(),!1;if(this.tokens.matches1(F.string))return!1;let e=!1,t=!1;for(;!this.tokens.matches1(F.string);)(!e&&this.tokens.matches1(F.braceL)||this.tokens.matches1(F.comma))&&(this.tokens.removeToken(),this.tokens.matches1(F.braceR)||(t=!0),this.tokens.matches2(F.name,F.comma)||this.tokens.matches2(F.name,F.braceR)||this.tokens.matches4(F.name,F.name,F.name,F.comma)||this.tokens.matches4(F.name,F.name,F.name,F.braceR))&&(e=!0),this.tokens.removeToken();return this.keepUnusedImports?!1:this.isTypeScriptTransformEnabled?!e:this.isFlowTransformEnabled?t&&!e:!1}removeRemainingImport(){for(;!this.tokens.matches1(F.string);)this.tokens.removeToken()}processIdentifier(){let e=this.tokens.currentToken();if(e.shadowsGlobal)return!1;if(e.identifierRole===W.ObjectShorthand)return this.processObjectShorthand();if(e.identifierRole!==W.Access)return!1;let t=this.importProcessor.getIdentifierReplacement(this.tokens.identifierNameForToken(e));if(!t)return!1;let n=this.tokens.currentIndex()+1;for(;n<this.tokens.tokens.length&&this.tokens.tokens[n].type===F.parenR;)n++;return this.tokens.tokens[n].type===F.parenL?this.tokens.tokenAtRelativeIndex(1).type===F.parenL&&this.tokens.tokenAtRelativeIndex(-1).type!==F._new?(this.tokens.replaceToken(`${t}.call(void 0, `),this.tokens.removeToken(),this.rootTransformer.processBalancedCode(),this.tokens.copyExpectedToken(F.parenR)):this.tokens.replaceToken(`(0, ${t})`):this.tokens.replaceToken(t),!0}processObjectShorthand(){let e=this.tokens.identifierName(),t=this.importProcessor.getIdentifierReplacement(e);return t?(this.tokens.replaceToken(`${e}: ${t}`),!0):!1}processExport(){if(this.tokens.matches2(F._export,F._enum)||this.tokens.matches3(F._export,F._const,F._enum))return this.hadNamedExport=!0,!1;if(this.tokens.matches2(F._export,F._default))return this.tokens.matches3(F._export,F._default,F._enum)?(this.hadDefaultExport=!0,!1):(this.processExportDefault(),!0);if(this.tokens.matches2(F._export,F.braceL))return this.processExportBindings(),!0;if(this.tokens.matches2(F._export,F.name)&&this.tokens.matchesContextualAtIndex(this.tokens.currentIndex()+1,P._type)){if(this.tokens.removeInitialToken(),this.tokens.removeToken(),this.tokens.matches1(F.braceL)){for(;!this.tokens.matches1(F.braceR);)this.tokens.removeToken();this.tokens.removeToken()}else this.tokens.removeToken(),this.tokens.matches1(F._as)&&(this.tokens.removeToken(),this.tokens.removeToken());return this.tokens.matchesContextual(P._from)&&this.tokens.matches1AtIndex(this.tokens.currentIndex()+1,F.string)&&(this.tokens.removeToken(),this.tokens.removeToken(),pE(this.tokens)),!0}if(this.hadNamedExport=!0,this.tokens.matches2(F._export,F._var)||this.tokens.matches2(F._export,F._let)||this.tokens.matches2(F._export,F._const))return this.processExportVar(),!0;if(this.tokens.matches2(F._export,F._function)||this.tokens.matches3(F._export,F.name,F._function))return this.processExportFunction(),!0;if(this.tokens.matches2(F._export,F._class)||this.tokens.matches3(F._export,F._abstract,F._class)||this.tokens.matches2(F._export,F.at))return this.processExportClass(),!0;if(this.tokens.matches2(F._export,F.star))return this.processExportStar(),!0;throw Error(`Unrecognized export syntax.`)}processAssignment(){let e=this.tokens.currentIndex(),t=this.tokens.tokens[e-1];if(t.isType||t.type!==F.name||t.shadowsGlobal||e>=2&&this.tokens.matches1AtIndex(e-2,F.dot)||e>=2&&[F._var,F._let,F._const].includes(this.tokens.tokens[e-2].type))return!1;let n=this.importProcessor.resolveExportBinding(this.tokens.identifierNameForToken(t));return n?(this.tokens.copyToken(),this.tokens.appendCode(` ${n} =`),!0):!1}processComplexAssignment(){let e=this.tokens.currentIndex(),t=this.tokens.tokens[e-1];if(t.type!==F.name||t.shadowsGlobal||e>=2&&this.tokens.matches1AtIndex(e-2,F.dot))return!1;let n=this.importProcessor.resolveExportBinding(this.tokens.identifierNameForToken(t));return n?(this.tokens.appendCode(` = ${n}`),this.tokens.copyToken(),!0):!1}processPreIncDec(){let e=this.tokens.currentIndex(),t=this.tokens.tokens[e+1];if(t.type!==F.name||t.shadowsGlobal||e+2<this.tokens.tokens.length&&(this.tokens.matches1AtIndex(e+2,F.dot)||this.tokens.matches1AtIndex(e+2,F.bracketL)||this.tokens.matches1AtIndex(e+2,F.parenL)))return!1;let n=this.tokens.identifierNameForToken(t),r=this.importProcessor.resolveExportBinding(n);return r?(this.tokens.appendCode(`${r} = `),this.tokens.copyToken(),!0):!1}processPostIncDec(){let e=this.tokens.currentIndex(),t=this.tokens.tokens[e],n=this.tokens.tokens[e+1];if(t.type!==F.name||t.shadowsGlobal||e>=1&&this.tokens.matches1AtIndex(e-1,F.dot))return!1;let r=this.tokens.identifierNameForToken(t),i=this.importProcessor.resolveExportBinding(r);if(!i)return!1;let a=this.tokens.rawCodeForToken(n),o=this.importProcessor.getIdentifierReplacement(r)||r;if(a===`++`)this.tokens.replaceToken(`(${o} = ${i} = ${o} + 1, ${o} - 1)`);else if(a===`--`)this.tokens.replaceToken(`(${o} = ${i} = ${o} - 1, ${o} + 1)`);else throw Error(`Unexpected operator: ${a}`);return this.tokens.removeToken(),!0}processExportDefault(){let e=!0;if(this.tokens.matches4(F._export,F._default,F._function,F.name)||this.tokens.matches5(F._export,F._default,F.name,F._function,F.name)&&this.tokens.matchesContextualAtIndex(this.tokens.currentIndex()+2,P._async)){this.tokens.removeInitialToken(),this.tokens.removeToken();let e=this.processNamedFunction();this.tokens.appendCode(` exports.default = ${e};`)}else if(this.tokens.matches4(F._export,F._default,F._class,F.name)||this.tokens.matches5(F._export,F._default,F._abstract,F._class,F.name)||this.tokens.matches3(F._export,F._default,F.at)){this.tokens.removeInitialToken(),this.tokens.removeToken(),this.copyDecorators(),this.tokens.matches1(F._abstract)&&this.tokens.removeToken();let e=this.rootTransformer.processNamedClass();this.tokens.appendCode(` exports.default = ${e};`)}else if(mE(this.isTypeScriptTransformEnabled,this.keepUnusedImports,this.tokens,this.declarationInfo))e=!1,this.tokens.removeInitialToken(),this.tokens.removeToken(),this.tokens.removeToken();else if(this.reactHotLoaderTransformer){let e=this.nameManager.claimFreeName(`_default`);this.tokens.replaceToken(`let ${e}; exports.`),this.tokens.copyToken(),this.tokens.appendCode(` = ${e} =`),this.reactHotLoaderTransformer.setExtractedDefaultExportName(e)}else this.tokens.replaceToken(`exports.`),this.tokens.copyToken(),this.tokens.appendCode(` =`);e&&(this.hadDefaultExport=!0)}copyDecorators(){for(;this.tokens.matches1(F.at);)if(this.tokens.copyToken(),this.tokens.matches1(F.parenL))this.tokens.copyExpectedToken(F.parenL),this.rootTransformer.processBalancedCode(),this.tokens.copyExpectedToken(F.parenR);else{for(this.tokens.copyExpectedToken(F.name);this.tokens.matches1(F.dot);)this.tokens.copyExpectedToken(F.dot),this.tokens.copyExpectedToken(F.name);this.tokens.matches1(F.parenL)&&(this.tokens.copyExpectedToken(F.parenL),this.rootTransformer.processBalancedCode(),this.tokens.copyExpectedToken(F.parenR))}}processExportVar(){this.isSimpleExportVar()?this.processSimpleExportVar():this.processComplexExportVar()}isSimpleExportVar(){let e=this.tokens.currentIndex();if(e++,e++,!this.tokens.matches1AtIndex(e,F.name))return!1;for(e++;e<this.tokens.tokens.length&&this.tokens.tokens[e].isType;)e++;return!!this.tokens.matches1AtIndex(e,F.eq)}processSimpleExportVar(){this.tokens.removeInitialToken(),this.tokens.copyToken();let e=this.tokens.identifierName();for(;!this.tokens.matches1(F.eq);)this.rootTransformer.processToken();let t=this.tokens.currentToken().rhsEndIndex;if(t==null)throw Error(`Expected = token with an end index.`);for(;this.tokens.currentIndex()<t;)this.rootTransformer.processToken();this.tokens.appendCode(`; exports.${e} = ${e}`)}processComplexExportVar(){this.tokens.removeInitialToken(),this.tokens.removeToken();let e=this.tokens.matches1(F.braceL);e&&this.tokens.appendCode(`(`);let t=0;for(;;)if(this.tokens.matches1(F.braceL)||this.tokens.matches1(F.dollarBraceL)||this.tokens.matches1(F.bracketL))t++,this.tokens.copyToken();else if(this.tokens.matches1(F.braceR)||this.tokens.matches1(F.bracketR))t--,this.tokens.copyToken();else if(t===0&&!this.tokens.matches1(F.name)&&!this.tokens.currentToken().isType)break;else if(this.tokens.matches1(F.eq)){let e=this.tokens.currentToken().rhsEndIndex;if(e==null)throw Error(`Expected = token with an end index.`);for(;this.tokens.currentIndex()<e;)this.rootTransformer.processToken()}else{let e=this.tokens.currentToken();if(o4(e)){let t=this.tokens.identifierName(),n=this.importProcessor.getIdentifierReplacement(t);if(n===null)throw Error(`Expected a replacement for ${t} in \`export var\` syntax.`);d4(e)&&(n=`${t}: ${n}`),this.tokens.replaceToken(n)}else this.rootTransformer.processToken()}if(e){let e=this.tokens.currentToken().rhsEndIndex;if(e==null)throw Error(`Expected = token with an end index.`);for(;this.tokens.currentIndex()<e;)this.rootTransformer.processToken();this.tokens.appendCode(`)`)}}processExportFunction(){this.tokens.replaceToken(``);let e=this.processNamedFunction();this.tokens.appendCode(` exports.${e} = ${e};`)}processNamedFunction(){if(this.tokens.matches1(F._function))this.tokens.copyToken();else if(this.tokens.matches2(F.name,F._function)){if(!this.tokens.matchesContextual(P._async))throw Error(`Expected async keyword in function export.`);this.tokens.copyToken(),this.tokens.copyToken()}if(this.tokens.matches1(F.star)&&this.tokens.copyToken(),!this.tokens.matches1(F.name))throw Error(`Expected identifier for exported function name.`);let e=this.tokens.identifierName();if(this.tokens.copyToken(),this.tokens.currentToken().isType)for(this.tokens.removeInitialToken();this.tokens.currentToken().isType;)this.tokens.removeToken();return this.tokens.copyExpectedToken(F.parenL),this.rootTransformer.processBalancedCode(),this.tokens.copyExpectedToken(F.parenR),this.rootTransformer.processPossibleTypeRange(),this.tokens.copyExpectedToken(F.braceL),this.rootTransformer.processBalancedCode(),this.tokens.copyExpectedToken(F.braceR),e}processExportClass(){this.tokens.removeInitialToken(),this.copyDecorators(),this.tokens.matches1(F._abstract)&&this.tokens.removeToken();let e=this.rootTransformer.processNamedClass();this.tokens.appendCode(` exports.${e} = ${e};`)}processExportBindings(){this.tokens.removeInitialToken(),this.tokens.removeToken();let e=fE(this.tokens),t=[];for(;;){if(this.tokens.matches1(F.braceR)){this.tokens.removeToken();break}let n=v3(this.tokens);for(;this.tokens.currentIndex()<n.endIndex;)this.tokens.removeToken();if(!(n.isType||!e&&this.shouldElideExportedIdentifier(n.leftName))){let e=n.rightName;e==="default"?this.hadDefaultExport=!0:this.hadNamedExport=!0;let r=n.leftName,i=this.importProcessor.getIdentifierReplacement(r);t.push(`exports.${e} = ${i||r};`)}if(this.tokens.matches1(F.braceR)){this.tokens.removeToken();break}if(this.tokens.matches2(F.comma,F.braceR)){this.tokens.removeToken(),this.tokens.removeToken();break}if(this.tokens.matches1(F.comma))this.tokens.removeToken();else throw Error(`Unexpected token: ${JSON.stringify(this.tokens.currentToken())}`)}if(this.tokens.matchesContextual(P._from)){this.tokens.removeToken();let e=this.tokens.stringValue();this.tokens.replaceTokenTrimmingLeftWhitespace(this.importProcessor.claimImportCode(e)),pE(this.tokens)}else this.tokens.appendCode(t.join(` `));this.tokens.matches1(F.semi)&&this.tokens.removeToken()}processExportStar(){for(this.tokens.removeInitialToken();!this.tokens.matches1(F.string);)this.tokens.removeToken();let e=this.tokens.stringValue();this.tokens.replaceTokenTrimmingLeftWhitespace(this.importProcessor.claimImportCode(e)),pE(this.tokens),this.tokens.matches1(F.semi)&&this.tokens.removeToken()}shouldElideExportedIdentifier(e){return this.isTypeScriptTransformEnabled&&!this.keepUnusedImports&&!this.declarationInfo.valueDeclarations.has(e)}},gE=class extends C3{constructor(e,t,n,r,i,a,o,s){super(),this.tokens=e,this.nameManager=t,this.helperManager=n,this.reactHotLoaderTransformer=r,this.isTypeScriptTransformEnabled=i,this.isFlowTransformEnabled=a,this.keepUnusedImports=o,this.nonTypeIdentifiers=i&&!o?a6(e,s):new Set,this.declarationInfo=i&&!o?dE(e):uE,this.injectCreateRequireForImportRequire=!!s.injectCreateRequireForImportRequire}process(){if(this.tokens.matches3(F._import,F.name,F.eq))return this.processImportEquals();if(this.tokens.matches4(F._import,F.name,F.name,F.eq)&&this.tokens.matchesContextualAtIndex(this.tokens.currentIndex()+1,P._type)){this.tokens.removeInitialToken();for(let e=0;e<7;e++)this.tokens.removeToken();return!0}if(this.tokens.matches2(F._export,F.eq))return this.tokens.replaceToken(`module.exports`),!0;if(this.tokens.matches5(F._export,F._import,F.name,F.name,F.eq)&&this.tokens.matchesContextualAtIndex(this.tokens.currentIndex()+2,P._type)){this.tokens.removeInitialToken();for(let e=0;e<8;e++)this.tokens.removeToken();return!0}if(this.tokens.matches1(F._import))return this.processImport();if(this.tokens.matches2(F._export,F._default))return this.processExportDefault();if(this.tokens.matches2(F._export,F.braceL))return this.processNamedExports();if(this.tokens.matches2(F._export,F.name)&&this.tokens.matchesContextualAtIndex(this.tokens.currentIndex()+1,P._type)){if(this.tokens.removeInitialToken(),this.tokens.removeToken(),this.tokens.matches1(F.braceL)){for(;!this.tokens.matches1(F.braceR);)this.tokens.removeToken();this.tokens.removeToken()}else this.tokens.removeToken(),this.tokens.matches1(F._as)&&(this.tokens.removeToken(),this.tokens.removeToken());return this.tokens.matchesContextual(P._from)&&this.tokens.matches1AtIndex(this.tokens.currentIndex()+1,F.string)&&(this.tokens.removeToken(),this.tokens.removeToken(),pE(this.tokens)),!0}return!1}processImportEquals(){let e=this.tokens.identifierNameAtIndex(this.tokens.currentIndex()+1);return this.shouldAutomaticallyElideImportedName(e)?lE(this.tokens):this.injectCreateRequireForImportRequire?(this.tokens.replaceToken(`const`),this.tokens.copyToken(),this.tokens.copyToken(),this.tokens.replaceToken(this.helperManager.getHelperName(`require`))):this.tokens.replaceToken(`const`),!0}processImport(){if(this.tokens.matches2(F._import,F.parenL))return!1;let e=this.tokens.snapshot();if(this.removeImportTypeBindings()){for(this.tokens.restoreToSnapshot(e);!this.tokens.matches1(F.string);)this.tokens.removeToken();this.tokens.removeToken(),pE(this.tokens),this.tokens.matches1(F.semi)&&this.tokens.removeToken()}return!0}removeImportTypeBindings(){if(this.tokens.copyExpectedToken(F._import),this.tokens.matchesContextual(P._type)&&!this.tokens.matches1AtIndex(this.tokens.currentIndex()+1,F.comma)&&!this.tokens.matchesContextualAtIndex(this.tokens.currentIndex()+1,P._from))return!0;if(this.tokens.matches1(F.string))return this.tokens.copyToken(),!1;this.tokens.matchesContextual(P._module)&&this.tokens.matchesContextualAtIndex(this.tokens.currentIndex()+2,P._from)&&this.tokens.copyToken();let e=!1,t=!1,n=!1;if(this.tokens.matches1(F.name)&&(this.shouldAutomaticallyElideImportedName(this.tokens.identifierName())?(this.tokens.removeToken(),this.tokens.matches1(F.comma)&&this.tokens.removeToken()):(e=!0,this.tokens.copyToken(),this.tokens.matches1(F.comma)&&(n=!0,this.tokens.removeToken()))),this.tokens.matches1(F.star))this.shouldAutomaticallyElideImportedName(this.tokens.identifierNameAtRelativeIndex(2))?(this.tokens.removeToken(),this.tokens.removeToken(),this.tokens.removeToken()):(n&&this.tokens.appendCode(`,`),e=!0,this.tokens.copyExpectedToken(F.star),this.tokens.copyExpectedToken(F.name),this.tokens.copyExpectedToken(F.name));else if(this.tokens.matches1(F.braceL)){for(n&&this.tokens.appendCode(`,`),this.tokens.copyToken();!this.tokens.matches1(F.braceR);){t=!0;let n=v3(this.tokens);if(n.isType||this.shouldAutomaticallyElideImportedName(n.rightName)){for(;this.tokens.currentIndex()<n.endIndex;)this.tokens.removeToken();this.tokens.matches1(F.comma)&&this.tokens.removeToken()}else{for(e=!0;this.tokens.currentIndex()<n.endIndex;)this.tokens.copyToken();this.tokens.matches1(F.comma)&&this.tokens.copyToken()}}this.tokens.copyExpectedToken(F.braceR)}return this.keepUnusedImports?!1:this.isTypeScriptTransformEnabled?!e:this.isFlowTransformEnabled?t&&!e:!1}shouldAutomaticallyElideImportedName(e){return this.isTypeScriptTransformEnabled&&!this.keepUnusedImports&&!this.nonTypeIdentifiers.has(e)}processExportDefault(){if(mE(this.isTypeScriptTransformEnabled,this.keepUnusedImports,this.tokens,this.declarationInfo))return this.tokens.removeInitialToken(),this.tokens.removeToken(),this.tokens.removeToken(),!0;if(!(this.tokens.matches4(F._export,F._default,F._function,F.name)||this.tokens.matches5(F._export,F._default,F.name,F._function,F.name)&&this.tokens.matchesContextualAtIndex(this.tokens.currentIndex()+2,P._async)||this.tokens.matches4(F._export,F._default,F._class,F.name)||this.tokens.matches5(F._export,F._default,F._abstract,F._class,F.name))&&this.reactHotLoaderTransformer){let e=this.nameManager.claimFreeName(`_default`);return this.tokens.replaceToken(`let ${e}; export`),this.tokens.copyToken(),this.tokens.appendCode(` ${e} =`),this.reactHotLoaderTransformer.setExtractedDefaultExportName(e),!0}return!1}processNamedExports(){if(!this.isTypeScriptTransformEnabled)return!1;this.tokens.copyExpectedToken(F._export),this.tokens.copyExpectedToken(F.braceL);let e=fE(this.tokens),t=!1;for(;!this.tokens.matches1(F.braceR);){let n=v3(this.tokens);if(n.isType||!e&&this.shouldElideExportedName(n.leftName)){for(;this.tokens.currentIndex()<n.endIndex;)this.tokens.removeToken();this.tokens.matches1(F.comma)&&this.tokens.removeToken()}else{for(t=!0;this.tokens.currentIndex()<n.endIndex;)this.tokens.copyToken();this.tokens.matches1(F.comma)&&this.tokens.copyToken()}}return this.tokens.copyExpectedToken(F.braceR),!this.keepUnusedImports&&e&&!t&&(this.tokens.removeToken(),this.tokens.removeToken(),pE(this.tokens)),!0}shouldElideExportedName(e){return this.isTypeScriptTransformEnabled&&!this.keepUnusedImports&&this.declarationInfo.typeDeclarations.has(e)&&!this.declarationInfo.valueDeclarations.has(e)}},_E=class extends C3{constructor(e,t,n){super(),this.rootTransformer=e,this.tokens=t,this.isImportsTransformEnabled=n}process(){return this.rootTransformer.processPossibleArrowParamEnd()||this.rootTransformer.processPossibleAsyncArrowWithTypeParams()||this.rootTransformer.processPossibleTypeRange()?!0:this.tokens.matches1(F._enum)?(this.processEnum(),!0):this.tokens.matches2(F._export,F._enum)?(this.processNamedExportEnum(),!0):this.tokens.matches3(F._export,F._default,F._enum)?(this.processDefaultExportEnum(),!0):!1}processNamedExportEnum(){if(this.isImportsTransformEnabled){this.tokens.removeInitialToken();let e=this.tokens.identifierNameAtRelativeIndex(1);this.processEnum(),this.tokens.appendCode(` exports.${e} = ${e};`)}else this.tokens.copyToken(),this.processEnum()}processDefaultExportEnum(){this.tokens.removeInitialToken(),this.tokens.removeToken();let e=this.tokens.identifierNameAtRelativeIndex(1);this.processEnum(),this.isImportsTransformEnabled?this.tokens.appendCode(` exports.default = ${e};`):this.tokens.appendCode(` export default ${e};`)}processEnum(){this.tokens.replaceToken(`const`),this.tokens.copyExpectedToken(F.name);let e=!1;this.tokens.matchesContextual(P._of)&&(this.tokens.removeToken(),e=this.tokens.matchesContextual(P._symbol),this.tokens.removeToken());let t=this.tokens.matches3(F.braceL,F.name,F.eq);this.tokens.appendCode(` = require("flow-enums-runtime")`);let n=!e&&!t;for(this.tokens.replaceTokenTrimmingLeftWhitespace(n?`.Mirrored([`:`({`);!this.tokens.matches1(F.braceR);){if(this.tokens.matches1(F.ellipsis)){this.tokens.removeToken();break}this.processEnumElement(e,t),this.tokens.matches1(F.comma)&&this.tokens.copyToken()}this.tokens.replaceToken(n?`]);`:`});`)}processEnumElement(e,t){if(e){let e=this.tokens.identifierName();this.tokens.copyToken(),this.tokens.appendCode(`: Symbol("${e}")`)}else t?(this.tokens.copyToken(),this.tokens.replaceTokenTrimmingLeftWhitespace(`:`),this.tokens.copyToken()):this.tokens.replaceToken(`"${this.tokens.identifierName()}"`)}};function vE(e){let t,n=e[0],r=1;for(;r<e.length;){let i=e[r],a=e[r+1];if(r+=2,(i===`optionalAccess`||i===`optionalCall`)&&n==null)return;i===`access`||i===`optionalAccess`?(t=n,n=a(n)):(i===`call`||i===`optionalCall`)&&(n=a((...e)=>n.call(t,...e)),t=void 0)}return n}var yE=`jest`,bE=[`mock`,`unmock`,`enableAutomock`,`disableAutomock`],xE=class e extends C3{__init(){this.hoistedFunctionNames=[]}constructor(t,n,r,i){super(),this.rootTransformer=t,this.tokens=n,this.nameManager=r,this.importProcessor=i,e.prototype.__init.call(this)}process(){return this.tokens.currentToken().scopeDepth===0&&this.tokens.matches4(F.name,F.dot,F.name,F.parenL)&&this.tokens.identifierName()===yE?!vE([this,`access`,e=>e.importProcessor,`optionalAccess`,e=>e.getGlobalNames,`call`,e=>e(),`optionalAccess`,e=>e.has,`call`,e=>e(yE)])&&this.extractHoistedCalls():!1}getHoistedCode(){return this.hoistedFunctionNames.length>0?this.hoistedFunctionNames.map(e=>`${e}();`).join(``):``}extractHoistedCalls(){this.tokens.removeToken();let e=!1;for(;this.tokens.matches3(F.dot,F.name,F.parenL);){let t=this.tokens.identifierNameAtIndex(this.tokens.currentIndex()+1);if(bE.includes(t)){let t=this.nameManager.claimFreeName(`__jestHoist`);this.hoistedFunctionNames.push(t),this.tokens.replaceToken(`function ${t}(){${yE}.`),this.tokens.copyToken(),this.tokens.copyToken(),this.rootTransformer.processBalancedCode(),this.tokens.copyExpectedToken(F.parenR),this.tokens.appendCode(`;}`),e=!1}else e?this.tokens.copyToken():this.tokens.replaceToken(`${yE}.`),this.tokens.copyToken(),this.tokens.copyToken(),this.rootTransformer.processBalancedCode(),this.tokens.copyExpectedToken(F.parenR),e=!0}return!0}},SE=class extends C3{constructor(e){super(),this.tokens=e}process(){if(this.tokens.matches1(F.num)){let e=this.tokens.currentTokenCode();if(e.includes(`_`))return this.tokens.replaceToken(e.replace(/_/g,``)),!0}return!1}},CE=class extends C3{constructor(e,t){super(),this.tokens=e,this.nameManager=t}process(){return this.tokens.matches2(F._catch,F.braceL)?(this.tokens.copyToken(),this.tokens.appendCode(` (${this.nameManager.claimFreeName(`e`)})`),!0):!1}},wE=class extends C3{constructor(e,t){super(),this.tokens=e,this.nameManager=t}process(){if(this.tokens.matches1(F.nullishCoalescing)){let e=this.tokens.currentToken();return this.tokens.tokens[e.nullishStartIndex].isAsyncOperation?this.tokens.replaceTokenTrimmingLeftWhitespace(`, async () => (`):this.tokens.replaceTokenTrimmingLeftWhitespace(`, () => (`),!0}if(this.tokens.matches1(F._delete)&&this.tokens.tokenAtRelativeIndex(1).isOptionalChainStart)return this.tokens.removeInitialToken(),!0;let e=this.tokens.currentToken().subscriptStartIndex;if(e!=null&&this.tokens.tokens[e].isOptionalChainStart&&this.tokens.tokenAtRelativeIndex(-1).type!==F._super){let t=this.nameManager.claimFreeName(`_`),n;if(n=e>0&&this.tokens.matches1AtIndex(e-1,F._delete)&&this.isLastSubscriptInChain()?`${t} => delete ${t}`:`${t} => ${t}`,this.tokens.tokens[e].isAsyncOperation&&(n=`async ${n}`),this.tokens.matches2(F.questionDot,F.parenL)||this.tokens.matches2(F.questionDot,F.lessThan))this.justSkippedSuper()&&this.tokens.appendCode(`.bind(this)`),this.tokens.replaceTokenTrimmingLeftWhitespace(`, 'optionalCall', ${n}`);else if(this.tokens.matches2(F.questionDot,F.bracketL))this.tokens.replaceTokenTrimmingLeftWhitespace(`, 'optionalAccess', ${n}`);else if(this.tokens.matches1(F.questionDot))this.tokens.replaceTokenTrimmingLeftWhitespace(`, 'optionalAccess', ${n}.`);else if(this.tokens.matches1(F.dot))this.tokens.replaceTokenTrimmingLeftWhitespace(`, 'access', ${n}.`);else if(this.tokens.matches1(F.bracketL))this.tokens.replaceTokenTrimmingLeftWhitespace(`, 'access', ${n}[`);else if(this.tokens.matches1(F.parenL))this.justSkippedSuper()&&this.tokens.appendCode(`.bind(this)`),this.tokens.replaceTokenTrimmingLeftWhitespace(`, 'call', ${n}(`);else throw Error(`Unexpected subscript operator in optional chain.`);return!0}return!1}isLastSubscriptInChain(){let e=0;for(let t=this.tokens.currentIndex()+1;;t++){if(t>=this.tokens.tokens.length)throw Error(`Reached the end of the code while finding the end of the access chain.`);if(this.tokens.tokens[t].isOptionalChainStart?e++:this.tokens.tokens[t].isOptionalChainEnd&&e--,e<0)return!0;if(e===0&&this.tokens.tokens[t].subscriptStartIndex!=null)return!1}}justSkippedSuper(){let e=0,t=this.tokens.currentIndex()-1;for(;;){if(t<0)throw Error(`Reached the start of the code while finding the start of the access chain.`);if(this.tokens.tokens[t].isOptionalChainStart?e--:this.tokens.tokens[t].isOptionalChainEnd&&e++,e<0)return!1;if(e===0&&this.tokens.tokens[t].subscriptStartIndex!=null)return this.tokens.tokens[t-1].type===F._super;t--}}},TE=class extends C3{constructor(e,t,n,r){super(),this.rootTransformer=e,this.tokens=t,this.importProcessor=n,this.options=r}process(){let e=this.tokens.currentIndex();if(this.tokens.identifierName()===`createReactClass`){let t=this.importProcessor&&this.importProcessor.getIdentifierReplacement(`createReactClass`);return t?this.tokens.replaceToken(`(0, ${t})`):this.tokens.copyToken(),this.tryProcessCreateClassCall(e),!0}if(this.tokens.matches3(F.name,F.dot,F.name)&&this.tokens.identifierName()===`React`&&this.tokens.identifierNameAtIndex(this.tokens.currentIndex()+2)===`createClass`){let t=this.importProcessor&&this.importProcessor.getIdentifierReplacement(`React`)||`React`;return t?(this.tokens.replaceToken(t),this.tokens.copyToken(),this.tokens.copyToken()):(this.tokens.copyToken(),this.tokens.copyToken(),this.tokens.copyToken()),this.tryProcessCreateClassCall(e),!0}return!1}tryProcessCreateClassCall(e){let t=this.findDisplayName(e);t&&this.classNeedsDisplayName()&&(this.tokens.copyExpectedToken(F.parenL),this.tokens.copyExpectedToken(F.braceL),this.tokens.appendCode(`displayName: '${t}',`),this.rootTransformer.processBalancedCode(),this.tokens.copyExpectedToken(F.braceR),this.tokens.copyExpectedToken(F.parenR))}findDisplayName(e){return e<2?null:this.tokens.matches2AtIndex(e-2,F.name,F.eq)||e>=2&&this.tokens.tokens[e-2].identifierRole===W.ObjectKey?this.tokens.identifierNameAtIndex(e-2):this.tokens.matches2AtIndex(e-2,F._export,F._default)?this.getDisplayNameFromFilename():null}getDisplayNameFromFilename(){let e=(this.options.filePath||`unknown`).split(`/`),t=e[e.length-1],n=t.lastIndexOf(`.`),r=n===-1?t:t.slice(0,n);return r===`index`&&e[e.length-2]?e[e.length-2]:r}classNeedsDisplayName(){let e=this.tokens.currentIndex();if(!this.tokens.matches2(F.parenL,F.braceL))return!1;let t=e+1,n=this.tokens.tokens[t].contextId;if(n==null)throw Error(`Expected non-null context ID on object open-brace.`);for(;e<this.tokens.tokens.length;e++){let t=this.tokens.tokens[e];if(t.type===F.braceR&&t.contextId===n){e++;break}if(this.tokens.identifierNameAtIndex(e)===`displayName`&&this.tokens.tokens[e].identifierRole===W.ObjectKey&&t.contextId===n)return!1}if(e===this.tokens.tokens.length)throw Error(`Unexpected end of input when processing React class.`);return this.tokens.matches1AtIndex(e,F.parenR)||this.tokens.matches2AtIndex(e,F.comma,F.parenR)}},EE=class e extends C3{__init(){this.extractedDefaultExportName=null}constructor(t,n){super(),this.tokens=t,this.filePath=n,e.prototype.__init.call(this)}setExtractedDefaultExportName(e){this.extractedDefaultExportName=e}getPrefixCode(){return`
      (function () {
        var enterModule = require('react-hot-loader').enterModule;
        enterModule && enterModule(module);
      })();`.replace(/\s+/g,` `).trim()}getSuffixCode(){let e=new Set;for(let t of this.tokens.tokens)!t.isType&&c4(t)&&t.identifierRole!==W.ImportDeclaration&&e.add(this.tokens.identifierNameForToken(t));let t=Array.from(e).map(e=>({variableName:e,uniqueLocalName:e}));return this.extractedDefaultExportName&&t.push({variableName:this.extractedDefaultExportName,uniqueLocalName:`default`}),`
;(function () {
  var reactHotLoader = require('react-hot-loader').default;
  var leaveModule = require('react-hot-loader').leaveModule;
  if (!reactHotLoader) {
    return;
  }
${t.map(({variableName:e,uniqueLocalName:t})=>`  reactHotLoader.register(${e}, "${t}", ${JSON.stringify(this.filePath||``)});`).join(`
`)}
  leaveModule(module);
})();`}process(){return!1}},eD=new Set(`break.case.catch.class.const.continue.debugger.default.delete.do.else.export.extends.finally.for.function.if.import.in.instanceof.new.return.super.switch.this.throw.try.typeof.var.void.while.with.yield.enum.implements.interface.let.package.private.protected.public.static.await.false.null.true`.split(`.`));function tD(e){if(e.length===0||!n4[e.charCodeAt(0)])return!1;for(let t=1;t<e.length;t++)if(!t4[e.charCodeAt(t)])return!1;return!eD.has(e)}var nD=class extends C3{constructor(e,t,n){super(),this.rootTransformer=e,this.tokens=t,this.isImportsTransformEnabled=n}process(){return this.rootTransformer.processPossibleArrowParamEnd()||this.rootTransformer.processPossibleAsyncArrowWithTypeParams()||this.rootTransformer.processPossibleTypeRange()?!0:this.tokens.matches1(F._public)||this.tokens.matches1(F._protected)||this.tokens.matches1(F._private)||this.tokens.matches1(F._abstract)||this.tokens.matches1(F._readonly)||this.tokens.matches1(F._override)||this.tokens.matches1(F.nonNullAssertion)?(this.tokens.removeInitialToken(),!0):this.tokens.matches1(F._enum)||this.tokens.matches2(F._const,F._enum)?(this.processEnum(),!0):this.tokens.matches2(F._export,F._enum)||this.tokens.matches3(F._export,F._const,F._enum)?(this.processEnum(!0),!0):!1}processEnum(e=!1){for(this.tokens.removeInitialToken();this.tokens.matches1(F._const)||this.tokens.matches1(F._enum);)this.tokens.removeToken();let t=this.tokens.identifierName();this.tokens.removeToken(),e&&!this.isImportsTransformEnabled&&this.tokens.appendCode(`export `),this.tokens.appendCode(`var ${t}; (function (${t})`),this.tokens.copyExpectedToken(F.braceL),this.processEnumBody(t),this.tokens.copyExpectedToken(F.braceR),e&&this.isImportsTransformEnabled?this.tokens.appendCode(`)(${t} || (exports.${t} = ${t} = {}));`):this.tokens.appendCode(`)(${t} || (${t} = {}));`)}processEnumBody(e){let t=null;for(;!this.tokens.matches1(F.braceR);){let{nameStringCode:n,variableName:r}=this.extractEnumKeyInfo(this.tokens.currentToken());this.tokens.removeInitialToken(),this.tokens.matches3(F.eq,F.string,F.comma)||this.tokens.matches3(F.eq,F.string,F.braceR)?this.processStringLiteralEnumMember(e,n,r):this.tokens.matches1(F.eq)?this.processExplicitValueEnumMember(e,n,r):this.processImplicitValueEnumMember(e,n,r,t),this.tokens.matches1(F.comma)&&this.tokens.removeToken(),t=r??`${e}[${n}]`}}extractEnumKeyInfo(e){if(e.type===F.name){let t=this.tokens.identifierNameForToken(e);return{nameStringCode:`"${t}"`,variableName:tD(t)?t:null}}if(e.type===F.string){let t=this.tokens.stringValueForToken(e);return{nameStringCode:this.tokens.code.slice(e.start,e.end),variableName:tD(t)?t:null}}throw Error(`Expected name or string at beginning of enum element.`)}processStringLiteralEnumMember(e,t,n){n==null?(this.tokens.appendCode(`${e}[${t}]`),this.tokens.copyToken(),this.tokens.copyToken(),this.tokens.appendCode(`;`)):(this.tokens.appendCode(`const ${n}`),this.tokens.copyToken(),this.tokens.copyToken(),this.tokens.appendCode(`; ${e}[${t}] = ${n};`))}processExplicitValueEnumMember(e,t,n){let r=this.tokens.currentToken().rhsEndIndex;if(r==null)throw Error(`Expected rhsEndIndex on enum assign.`);if(n!=null){for(this.tokens.appendCode(`const ${n}`),this.tokens.copyToken();this.tokens.currentIndex()<r;)this.rootTransformer.processToken();this.tokens.appendCode(`; ${e}[${e}[${t}] = ${n}] = ${t};`)}else{for(this.tokens.appendCode(`${e}[${e}[${t}]`),this.tokens.copyToken();this.tokens.currentIndex()<r;)this.rootTransformer.processToken();this.tokens.appendCode(`] = ${t};`)}}processImplicitValueEnumMember(e,t,n,r){let i=r==null?`0`:`${r} + 1`;n!=null&&(this.tokens.appendCode(`const ${n} = ${i}; `),i=n),this.tokens.appendCode(`${e}[${e}[${t}] = ${i}] = ${t};`)}},rD=class e{__init(){this.transformers=[]}__init2(){this.generatedVariables=[]}constructor(t,n,r,i){e.prototype.__init.call(this),e.prototype.__init2.call(this),this.nameManager=t.nameManager,this.helperManager=t.helperManager;let{tokenProcessor:a,importProcessor:o}=t;this.tokens=a,this.isImportsTransformEnabled=n.includes(`imports`),this.isReactHotLoaderTransformEnabled=n.includes(`react-hot-loader`),this.disableESTransforms=!!i.disableESTransforms,i.disableESTransforms||(this.transformers.push(new wE(a,this.nameManager)),this.transformers.push(new SE(a)),this.transformers.push(new CE(a,this.nameManager))),n.includes(`jsx`)&&(i.jsxRuntime!==`preserve`&&this.transformers.push(new w3(this,a,o,this.nameManager,i)),this.transformers.push(new TE(this,a,o,i)));let s=null;if(n.includes(`react-hot-loader`)){if(!i.filePath)throw Error(`filePath is required when using the react-hot-loader transform.`);s=new EE(a,i.filePath),this.transformers.push(s)}if(n.includes(`imports`)){if(o===null)throw Error(`Expected non-null importProcessor with imports transform enabled.`);this.transformers.push(new hE(this,a,o,this.nameManager,this.helperManager,s,r,!!i.enableLegacyTypeScriptModuleInterop,n.includes(`typescript`),n.includes(`flow`),!!i.preserveDynamicImport,!!i.keepUnusedImports))}else this.transformers.push(new gE(a,this.nameManager,this.helperManager,s,n.includes(`typescript`),n.includes(`flow`),!!i.keepUnusedImports,i));n.includes(`flow`)&&this.transformers.push(new _E(this,a,n.includes(`imports`))),n.includes(`typescript`)&&this.transformers.push(new nD(this,a,n.includes(`imports`))),n.includes(`jest`)&&this.transformers.push(new xE(this,a,this.nameManager,o))}transform(){this.tokens.reset(),this.processBalancedCode();let e=this.isImportsTransformEnabled?`"use strict";`:``;for(let t of this.transformers)e+=t.getPrefixCode();e+=this.helperManager.emitHelpers(),e+=this.generatedVariables.map(e=>` var ${e};`).join(``);for(let t of this.transformers)e+=t.getHoistedCode();let t=``;for(let e of this.transformers)t+=e.getSuffixCode();let n=this.tokens.finish(),{code:r}=n;if(r.startsWith(`#!`)){let i=r.indexOf(`
`);return i===-1&&(i=r.length,r+=`
`),{code:r.slice(0,i+1)+e+r.slice(i+1)+t,mappings:this.shiftMappings(n.mappings,e.length)}}return{code:e+r+t,mappings:this.shiftMappings(n.mappings,e.length)}}processBalancedCode(){let e=0,t=0;for(;!this.tokens.isAtEnd();){if(this.tokens.matches1(F.braceL)||this.tokens.matches1(F.dollarBraceL))e++;else if(this.tokens.matches1(F.braceR)){if(e===0)return;e--}if(this.tokens.matches1(F.parenL))t++;else if(this.tokens.matches1(F.parenR)){if(t===0)return;t--}this.processToken()}}processToken(){if(this.tokens.matches1(F._class))this.processClass();else{for(let e of this.transformers)if(e.process())return;this.tokens.copyToken()}}processNamedClass(){if(!this.tokens.matches2(F._class,F.name))throw Error(`Expected identifier for exported class name.`);let e=this.tokens.identifierNameAtIndex(this.tokens.currentIndex()+1);return this.processClass(),e}processClass(){let e=rE(this,this.tokens,this.nameManager,this.disableESTransforms),t=(e.headerInfo.isExpression||!e.headerInfo.className)&&e.staticInitializerNames.length+e.instanceInitializerNames.length>0,n=e.headerInfo.className;t&&(n=this.nameManager.claimFreeName(`_class`),this.generatedVariables.push(n),this.tokens.appendCode(` (${n} =`));let r=this.tokens.currentToken().contextId;if(r==null)throw Error(`Expected class to have a context ID.`);for(this.tokens.copyExpectedToken(F._class);!this.tokens.matchesContextIdAndLabel(F.braceL,r);)this.processToken();this.processClassBody(e,n);let i=e.staticInitializerNames.map(e=>`${n}.${e}()`);t?this.tokens.appendCode(`, ${i.map(e=>`${e}, `).join(``)}${n})`):e.staticInitializerNames.length>0&&this.tokens.appendCode(` ${i.map(e=>`${e};`).join(` `)}`)}processClassBody(e,t){let{headerInfo:n,constructorInsertPos:r,constructorInitializerStatements:i,fields:a,instanceInitializerNames:o,rangesToRemove:s}=e,c=0,l=0,u=this.tokens.currentToken().contextId;if(u==null)throw Error(`Expected non-null context ID on class.`);this.tokens.copyExpectedToken(F.braceL),this.isReactHotLoaderTransformEnabled&&this.tokens.appendCode(`__reactstandin__regenerateByEval(key, code) {this[key] = eval(code);}`);let d=i.length+o.length>0;if(r===null&&d){let e=this.makeConstructorInitCode(i,o,t);if(n.hasSuperclass){let t=this.nameManager.claimFreeName(`args`);this.tokens.appendCode(`constructor(...${t}) { super(...${t}); ${e}; }`)}else this.tokens.appendCode(`constructor() { ${e}; }`)}for(;!this.tokens.matchesContextIdAndLabel(F.braceR,u);)if(c<a.length&&this.tokens.currentIndex()===a[c].start){let e=!1;for(this.tokens.matches1(F.bracketL)?this.tokens.copyTokenWithPrefix(`${a[c].initializerName}() {this`):this.tokens.matches1(F.string)||this.tokens.matches1(F.num)?(this.tokens.copyTokenWithPrefix(`${a[c].initializerName}() {this[`),e=!0):this.tokens.copyTokenWithPrefix(`${a[c].initializerName}() {this.`);this.tokens.currentIndex()<a[c].end;)e&&this.tokens.currentIndex()===a[c].equalsIndex&&this.tokens.appendCode(`]`),this.processToken();this.tokens.appendCode(`}`),c++}else if(l<s.length&&this.tokens.currentIndex()>=s[l].start){for(this.tokens.currentIndex()<s[l].end&&this.tokens.removeInitialToken();this.tokens.currentIndex()<s[l].end;)this.tokens.removeToken();l++}else this.tokens.currentIndex()===r&&(this.tokens.copyToken(),d&&this.tokens.appendCode(`;${this.makeConstructorInitCode(i,o,t)};`)),this.processToken();this.tokens.copyExpectedToken(F.braceR)}makeConstructorInitCode(e,t,n){return[...e,...t.map(e=>`${n}.prototype.${e}.call(this)`)].join(`;`)}processPossibleArrowParamEnd(){if(this.tokens.matches2(F.parenR,F.colon)&&this.tokens.tokenAtRelativeIndex(1).isType){let e=this.tokens.currentIndex()+1;for(;this.tokens.tokens[e].isType;)e++;if(this.tokens.matches1AtIndex(e,F.arrow)){for(this.tokens.removeInitialToken();this.tokens.currentIndex()<e;)this.tokens.removeToken();return this.tokens.replaceTokenTrimmingLeftWhitespace(`) =>`),!0}}return!1}processPossibleAsyncArrowWithTypeParams(){if(!this.tokens.matchesContextual(P._async)&&!this.tokens.matches1(F._async))return!1;let e=this.tokens.tokenAtRelativeIndex(1);if(e.type!==F.lessThan||!e.isType)return!1;let t=this.tokens.currentIndex()+1;for(;this.tokens.tokens[t].isType;)t++;if(this.tokens.matches1AtIndex(t,F.parenL)){for(this.tokens.replaceToken(`async (`),this.tokens.removeInitialToken();this.tokens.currentIndex()<t;)this.tokens.removeToken();return this.tokens.removeToken(),this.processBalancedCode(),this.processToken(),!0}return!1}processPossibleTypeRange(){if(this.tokens.currentToken().isType){for(this.tokens.removeInitialToken();this.tokens.currentToken().isType;)this.tokens.removeToken();return!0}return!1}shiftMappings(e,t){for(let n=0;n<e.length;n++){let r=e[n];r!==void 0&&(e[n]=r+t)}return e}};t((e=>{e.__esModule=!0,e.LinesAndColumns=void 0;var t=`
`,n=`\r`;e.LinesAndColumns=function(){function e(e){this.string=e;for(var r=[0],i=0;i<e.length;)switch(e[i]){case t:i+=t.length,r.push(i);break;case n:i+=n.length,e[i]===t&&(i+=t.length),r.push(i);break;default:i++}this.offsets=r}return e.prototype.locationForIndex=function(e){if(e<0||e>this.string.length)return null;for(var t=0,n=this.offsets;n[t+1]<=e;)t++;var r=e-n[t];return{line:t,column:r}},e.prototype.indexForLocation=function(e){var t=e.line,n=e.column;return t<0||t>=this.offsets.length||n<0||n>this.lengthOfLine(t)?null:this.offsets[t]+n},e.prototype.lengthOfLine=function(e){var t=this.offsets[e];return(e===this.offsets.length-1?this.string.length:this.offsets[e+1])-t},e}()}))();function iD(e){let t=new Set;for(let n=0;n<e.tokens.length;n++)e.matches1AtIndex(n,F._import)&&!e.matches3AtIndex(n,F._import,F.name,F.eq)&&aD(e,n,t);return t}function aD(e,t,n){t++,e.matches1AtIndex(t,F.parenL)||(e.matches1AtIndex(t,F.name)&&(n.add(e.identifierNameAtIndex(t)),t++,e.matches1AtIndex(t,F.comma)&&t++),e.matches1AtIndex(t,F.star)&&(t+=2,n.add(e.identifierNameAtIndex(t)),t++),e.matches1AtIndex(t,F.braceL)&&(t++,oD(e,t,n)))}function oD(e,t,n){for(;;){if(e.matches1AtIndex(t,F.braceR))return;let r=v3(e,t);if(t=r.endIndex,r.isType||n.add(r.rightName),e.matches2AtIndex(t,F.comma,F.braceR)||e.matches1AtIndex(t,F.braceR))return;if(e.matches1AtIndex(t,F.comma))t++;else throw Error(`Unexpected token: ${JSON.stringify(e.tokens[t])}`)}}function sD(e,t){{let e=t;Tb.strictCheck(e)}try{let n=cD(e,t),r=new rD(n,t.transforms,!!t.enableLegacyBabel5ModuleInterop,t).transform(),i={code:r.code};if(t.sourceMapOptions){if(!t.filePath)throw Error(`filePath must be specified when generating a source map.`);i={...i,sourceMap:db(r,t.filePath,t.sourceMapOptions,e,n.tokenProcessor.tokens)}}return i}catch(e){throw t.filePath&&(e.message=`Error transforming ${t.filePath}: ${e.message}`),e}}function cD(e,t){let n=t.transforms.includes(`jsx`),r=t.transforms.includes(`typescript`),i=t.transforms.includes(`flow`),a=t.disableESTransforms===!0,o=eE(e,n,r,i),s=o.tokens,c=o.scopes,l=new bb(e,s),u=new mb(l),d=new nE(e,s,i,a,u),f=!!t.enableLegacyTypeScriptModuleInterop,p=null;return t.transforms.includes(`imports`)?((p=new o6(l,d,f,t,t.transforms.includes(`typescript`),!!t.keepUnusedImports,u)).preprocessTokens(),hb(d,c,p.getGlobalNames()),t.transforms.includes(`typescript`)&&!t.keepUnusedImports&&p.pruneTypeOnlyImports()):t.transforms.includes(`typescript`)&&!t.keepUnusedImports&&hb(d,c,iD(d)),{tokenProcessor:d,scopes:c,nameManager:l,importProcessor:p,helperManager:u}}function lD(e,t,n){let r=n?.outputFiles?.find(e=>e.name.endsWith(`.js`))?.text;if(!r)try{r=sD(e,{transforms:[`typescript`],filePath:t}).code}catch(e){throw Error(`Failed to transpile ${t} as TypeScript: ${e.message??String(e)}`)}return r.replace(/^(?:import|export)\s+.*(?:from\s+)?["'][^"']*["'];?\s*$/gm,``).replace(/^\s*export\s*\{[^}]*\};?\s*$/gm,``).replace(/^(?:const|let|var)\s+\{[^}]*\}\s*=\s*require\s*\([^)]*\);?\s*$/gm,``).replace(/^\s+/,``)}var uD=new TextDecoder;function dD(e){let t=[];for(let n=0;n<e.length;n++){let r=e[n];if(r===`\\`&&n+1<e.length){let r=e[n+1];if(r===`\\`){t.push(92),n+=1;continue}if(r===`n`){t.push(10),n+=1;continue}if(r===`r`){t.push(13),n+=1;continue}if(r===`t`){t.push(9),n+=1;continue}if(n+3<e.length&&r>=`0`&&r<=`7`&&e[n+2]>=`0`&&e[n+2]<=`7`&&e[n+3]>=`0`&&e[n+3]<=`7`){t.push(Number.parseInt(e.slice(n+1,n+4),8)&255),n+=3;continue}if(r===`x`&&n+3<e.length){let r=Number.parseInt(e.slice(n+2,n+4),16);if(!Number.isNaN(r)){t.push(r&255),n+=3;continue}}}let i=e.charCodeAt(n);if(i<128)t.push(i);else for(let e of new TextEncoder().encode(r))t.push(e)}return uD.decode(new Uint8Array(t))}function fD(e){switch(e){case`0`:return[0n,0n];case`1`:return[1n,0n];case`z`:case`Z`:return[0n,1n];default:return[1n,1n]}}function pD(e,t){if(t<=0)return[0n,0n];let n=e.replace(/_/g,``);if(n.length===0)return[0n,0n];let r=n;if(r.length<t){let e=r[0].toLowerCase();r=(e===`x`?`x`:e===`z`?`z`:`0`).repeat(t-r.length)+r}else r.length>t&&(r=r.slice(r.length-t));let i=0n,a=0n;for(let e=0;e<r.length;e++){i<<=1n,a<<=1n;let t=r[e];t===`1`?i|=1n:t===`z`||t===`Z`?a|=1n:(t===`x`||t===`X`)&&(i|=1n,a|=1n)}return[i,a]}function mD(e){if(e.length===0)return e;let t=e[0].indexOf(`.`);if(t<=0)return e;let n=e[0].slice(0,t+1);for(let t=1;t<e.length;t++)if(!e[t].startsWith(n)||e[t].length===n.length)return e;return e.map(e=>e.slice(n.length))}function hD(e){return/^\[[^\]]+\]$/.test(e)}function gD(e,t){let n=Math.max(1,t?.maxTransitions??5e5),r=[],i=[],a=new Map,o=[],s,c=!1,l=0,u=e.length,d=()=>{for(;l<u&&e.charCodeAt(l)<=32;)l++;if(l>=u)return null;let t=l;for(;l<u&&e.charCodeAt(l)>32;)l++;return e.slice(t,l)},f=()=>{let e=[];for(;;){let t=d();if(t===null||t===`$end`)break;e.push(t)}return e},p=()=>{for(;;){let e=d();if(e===null||e===`$end`)break}};for(;;){let e=d();if(e===null)break;if(e===`$enddefinitions`){p();break}if(e===`$timescale`){let e=f().join(``).trim();e.length>0&&(s=e)}else if(e===`$scope`){let e=f();e.length>=2&&o.push(e[1])}else if(e===`$upscope`)p(),o.pop();else if(e===`$var`){let e=f();if(e.length>=4){let t=e[0].toLowerCase(),n=Number.parseInt(e[1],10),s=e[2],c=e.slice(3);c.length>1&&hD(c[c.length-1])&&c.pop();let l=c.join(` `),u=t===`string`||n===0?`string`:t===`real`||t===`realtime`?`real`:`bits`,d=u===`string`?0:u===`real`?64:Number.isFinite(n)&&n>0?n:1,f=o.length>0?`${o.join(`.`)}.${l}`:l,p=r.length;r.push(u===`bits`?{name:f,width:d}:{name:f,width:d,kind:u}),i.push(f);let m=a.get(s);m||(m=[],a.set(s,m)),m.push(p)}}else e===`$comment`?f().join(` `).includes(`VCD dump limit reached`)&&(c=!0):e.startsWith(`$`)&&p()}let m=mD(i);for(let e=0;e<r.length;e++)r[e].name=m[e];let h=r.map(e=>e.kind===`string`||e.kind===`real`?{timestamps:[],values:[],strings:[]}:{timestamps:[],values:[]}),g=null,_=0,ee=0,v=(e,t,r)=>{let i=h[e],a=g??0,o=i.timestamps.length;if(o>0&&i.timestamps[o-1]===a)return i.values[o-1]=t,i.masks?i.masks[o-1]=r:r!==0n&&(i.masks=Array(o).fill(0n),i.masks[o-1]=r),o>1&&i.values[o-2]===t&&(i.masks?i.masks[o-2]:0n)===r&&(i.timestamps.pop(),i.values.pop(),i.masks?.pop(),ee--),!0;if(o>0&&i.values[o-1]===t&&(i.masks?i.masks[o-1]:0n)===r)return!0;if(ee>=n)return c=!0,!1;if(i.timestamps.push(a),i.values.push(t),i.masks)i.masks.push(r);else if(r!==0n){let e=Array(o+1).fill(0n);e[o]=r,i.masks=e}return ee++,a>_&&(_=a),!0},te=(e,t)=>{let r=h[e],i=r.strings;if(!i)return!0;let a=g??0,o=r.timestamps.length;return o>0&&r.timestamps[o-1]===a?(i[o-1]=t,o>1&&i[o-2]===t&&(r.timestamps.pop(),r.values.pop(),i.pop(),ee--),!0):o>0&&i[o-1]===t?!0:ee>=n?(c=!0,!1):(r.timestamps.push(a),r.values.push(0n),i.push(t),ee++,a>_&&(_=a),!0)},y=!1;for(;!y;){let e=d();if(e===null)break;if(e===`$comment`){f().join(` `).includes(`VCD dump limit reached`)&&(c=!0);continue}if(e===`$dumpvars`||e===`$dumpoff`||e===`$dumpon`||e===`$dumpall`||e===`$end`)continue;if(e.startsWith(`$`)){p();continue}if(e.startsWith(`#`)){let t=Number(e.slice(1));if(!Number.isFinite(t))continue;g!==null&&g>_&&(_=g),g=t;continue}let t=e[0];if(t===`b`||t===`B`){let t=d();if(t===null)break;let n=a.get(t);if(!n)continue;g===null&&(g=0);let i=e.slice(1);for(let e of n){let[t,n]=pD(i,r[e].width);if(!v(e,t,n)){y=!0;break}}}else if(t===`r`||t===`R`){let t=d();if(t===null)break;let n=a.get(t);if(!n)continue;g===null&&(g=0);let r=e.slice(1);for(let e of n)if(!te(e,r)){y=!0;break}}else if(t===`s`||t===`S`){let t=d();if(t===null)break;let n=a.get(t);if(!n)continue;g===null&&(g=0);let r=dD(e.slice(1));for(let e of n)if(!te(e,r)){y=!0;break}}else if((t===`0`||t===`1`||t===`x`||t===`X`||t===`z`||t===`Z`)&&e.length>=2){let n=e.slice(1),r=a.get(n);if(!r)continue;g===null&&(g=0);let[i,o]=fD(t);for(let e of r)if(!v(e,i,o)){y=!0;break}}}!y&&g!==null&&g>_&&(_=g);let ne={signals:r,snapshots:[],tracks:h,endTime:_,transitionCount:ee,rawVcd:e};return s!==void 0&&(ne.timescale=s),c&&(ne.truncated=!0),ne}function _D(e){return e===`logic`||e===`clock`||e===`reset`}function vD(e){return e.kind===`string`?`string`:e.is4state?`FourStateSignalValue`:`bigint`}function yD(e,t){return`${function(e){return Object.values(e).some(e=>e.kind!==`clock`&&e.direction!==`output`&&e.is4state)}(t)?`import type { FourStateSignalValue, ModuleDefinition } from "@celox-sim/celox";`:`import type { ModuleDefinition } from "@celox-sim/celox";`}

export interface ${e}Ports {
${Object.entries(t).filter(([,e])=>e.kind!==`clock`).map(([e,t])=>{let n=t.kind===`string`?`string`:`bigint`;return t.isArray?`  readonly ${e}: { at(i: number): ${n};${t.direction===`output`?``:` set(i: number, value: ${vD(t)}): void;`} readonly length: number };`:t.direction===`output`?`  readonly ${e}: ${n};`:[`  get ${e}(): ${n};`,`  set ${e}(value: ${vD(t)});`].join(`
`)}).join(`
`)}
}

export declare const ${e}: ModuleDefinition<${e}Ports>;
`}function bD(e){let t={};for(let[n,r]of Object.entries(e)){let e=r.kind??r.type??`logic`,i=e===`clock`||e===`reset`||e===`bit`||e===`string`?e:`logic`;t[n]={direction:r.direction===`output`||r.direction===`inout`?r.direction:`input`,kind:i,width:r.width||1,is4state:r.is4state??r.is_4state??_D(i),...r.arrayDims?.length?{isArray:!0}:{}}}return t}function xD(e){let t={},n=/(\w+)\s*:\s*(input|output|inout)\s+(?:'[_a-zA-Z]*\s+)?(logic|bit|clock|reset)(?:<(\d+)>)?/g,r;for(;(r=n.exec(e))!==null;){let e=r[3];t[r[1]]={direction:r[2],kind:e,width:r[4]?parseInt(r[4],10):1,is4state:_D(e)}}return t}function SD(e,t){if(e.length===0||e[0]>t)return-1;let n=0,r=e.length-1;for(;n<r;){let i=n+r+1>>>1;e[i]<=t?n=i:r=i-1}return n}function CD(e){return!e||e.signals.length===0?!1:e.tracks?e.tracks.some(e=>e.timestamps.length>0):e.snapshots.length>0}function wD(e){if(e.endTime!==void 0)return e.endTime;if(e.tracks){let t=0;for(let n of e.tracks)if(n.timestamps.length>0){let e=n.timestamps[n.timestamps.length-1];e>t&&(t=e)}return t}return e.snapshots.length>0?e.snapshots[e.snapshots.length-1].timestamp:0}function TD(e,t,n){if(t<0||t>=e.signals.length)return;if(e.tracks){let r=e.tracks[t];if(!r)return;let i=SD(r.timestamps,n);return i<0?void 0:{value:r.values[i]??0n,mask:r.masks?.[i]??0n,string:r.strings?.[i]}}let r=e.snapshots;if(r.length===0||r[0].timestamp>n)return;let i=0,a=r.length-1;for(;i<a;){let e=i+a+1>>>1;r[e].timestamp<=n?i=e:a=e-1}let o=r[i];return{value:o.values[t]??0n,mask:o.masks?.[t]??0n,string:o.strings?.[t]}}function ED(e){let t=``,n=e;do t=String.fromCharCode(n%94+33)+t,n=Math.floor(n/94)-1;while(n>=0);return t}function eO(e){let t=new TextEncoder().encode(e),n=``;for(let e of t)n+=e===92?`\\\\`:e>=33&&e<=126?String.fromCharCode(e):`\\${e.toString(8).padStart(3,`0`)}`;return n}function tO(e,t,n){if(n===0n)return e===1?`${t&1n}`:t.toString(2);let r=``;for(let i=e-1;i>=0;i--){let e=BigInt(i),a=n>>e&1n,o=t>>e&1n;r+=a===0n?o===0n?`0`:`1`:o===0n?`z`:`x`}return r}function nO(e,t,n,r,i){return e.kind===`string`?`s${eO(r??``)} ${i}`:e.kind===`real`?`r${r??`0`} ${i}`:e.width===1?`${tO(1,t,n)}${i}`:`b${tO(e.width,t,n)} ${i}`}function rO(e){let t=[];t.push(`$date`,`  ${new Date().toISOString()}`,`$end`),t.push(`$version celox-playground $end`),t.push(`$timescale ${e.timescale??`1ps`} $end`),t.push(`$scope module top $end`);let n=e.signals.map((e,t)=>ED(t));for(let r=0;r<e.signals.length;r++){let i=e.signals[r],a=i.kind===`string`?`string`:i.kind===`real`?`real`:`wire`;t.push(`$var ${a} ${i.width} ${n[r]} ${i.name} $end`)}if(t.push(`$upscope $end`),t.push(`$enddefinitions $end`),e.tracks&&e.snapshots.length===0){let r=new Map;for(let t=0;t<e.tracks.length;t++){let n=e.tracks[t];for(let e=0;e<n.timestamps.length;e++){let i=n.timestamps[e],a=r.get(i);a||(a=[],r.set(i,a)),a.push([t,e])}}let i=[...r.keys()].sort((e,t)=>e-t);if(t.push(`$dumpvars`),i.length>0){let a=r.get(i[0])??[];for(let[r,i]of a){let a=e.tracks[r];t.push(nO(e.signals[r],a.values[i]??0n,a.masks?.[i]??0n,a.strings?.[i],n[r]))}}t.push(`$end`);for(let a of i){t.push(`#${a}`);for(let[i,o]of r.get(a)??[]){let r=e.tracks[i];t.push(nO(e.signals[i],r.values[o]??0n,r.masks?.[o]??0n,r.strings?.[o],n[i]))}}return e.endTime!==void 0&&(i.length===0||i[i.length-1]<e.endTime)&&t.push(`#${e.endTime}`),`${t.join(`
`)}
`}if(t.push(`$dumpvars`),e.snapshots.length>0){let r=e.snapshots[0];for(let i=0;i<e.signals.length;i++)t.push(nO(e.signals[i],r.values[i]??0n,r.masks?.[i]??0n,r.strings?.[i],n[i]))}t.push(`$end`);let r=null,i=null,a=null;for(let o of e.snapshots){t.push(`#${o.timestamp}`);let s=e.signals.map((e,t)=>o.masks?.[t]??0n),c=e.signals.map((e,t)=>o.strings?.[t]);for(let l=0;l<e.signals.length;l++){let u=o.values[l]??0n,d=s[l],f=c[l];(!r||r[l]!==u||i&&i[l]!==d||a&&a[l]!==f)&&t.push(nO(e.signals[l],u,d,f,n[l]))}r=[...o.values],i=s,a=c}return`${t.join(`
`)}
`}var iO=[{value:`hex`,label:`Hex`},{value:`dec`,label:`Dec`},{value:`oct`,label:`Oct`},{value:`bin`,label:`Bin`}];function aO(e,t,n){switch(n){case`hex`:return`0x${e.toString(16).toUpperCase()}`;case`dec`:return e.toString(10);case`oct`:return`0o${e.toString(8)}`;case`bin`:return`0b${e.toString(2).padStart(t,`0`)}`}}function oO(e,t,n,r,i){let a=Math.max(1,Math.ceil(n/r)),o=``;for(let i=a-1;i>=0;i--){let a=i*r,s=Math.min(n,a+r),c=!1,l=!1,u=0;for(let n=a;n<s;n++){let r=BigInt(n),i=t>>r&1n,o=e>>r&1n;i===0n?o!==0n&&(u|=1<<n-a):o===0n?l=!0:c=!0}o+=c?`X`:l?`Z`:u.toString(1<<r).toUpperCase()}return`${i}${o}`}function sO(e,t,n,r){if(n<=1)return(t&1n)==0n?(e&1n)==0n?`0`:`1`:(e&1n)==0n?`Z`:`X`;if(t===0n)return aO(e,n,r);if(r===`bin`)return`0b${tO(n,e,t)}`;if(r===`oct`)return oO(e,t,n,3,`0o`);if(r===`hex`)return oO(e,t,n,4,`0x`);let i=(1n<<BigInt(n))-1n;if((t&i)===i){if((e&i)===i)return`X`;if((e&i)===0n)return`Z`}return oO(e,t,n,4,`0x`)}function cO(e,t,n){return e.kind===`string`?`"${t.string??``}"`:e.kind===`real`?t.string??`0`:sO(t.value,t.mask,e.width,n)}function lO(e){return e<=8?`dec`:`hex`}var uO=`#0d1117`,dO=`#161b22`,fO=`#3fb950`,pO=`#58a6ff`,mO=`#0d2847`,hO=`#f85149`,gO=`rgba(248, 81, 73, 0.22)`,_O=`#d29922`,vO=`rgba(210, 153, 34, 0.18)`,yO=`#a371f7`,bO=`#261640`,xO=`#8b949e`,SO=`#21262d`,CO=`#c9d1d9`,wO=`#8b949e`,TO=`#e94560`,EO=`#0f1419`,ek=30,tk=150,nk=230,rk=26,ik=5,ak=3;function ok(e,t){return(t&1n)==0n?(e&1n)==0n?`0`:`1`:(e&1n)==0n?`z`:`x`}function sk(e,t){return ok(e.values[t]??0n,e.masks?.[t]??0n)}function ck(e,t,n,r){return e.kind===`string`||e.kind===`real`?(t.strings?.[r]??``)===(n.strings?.[r]??``):(t.values[r]??0n)===(n.values[r]??0n)&&(t.masks?.[r]??0n)===(n.masks?.[r]??0n)}var lk=class{canvas;ctx;trace=null;nameWidth=tk;scrollX=0;scrollY=0;pxPerUnit=4;cursorTime=null;container;resizeObs;radixMap=new Map;ctxMenu=null;constructor(e){this.container=e,this.canvas=document.createElement(`canvas`),this.canvas.style.cssText=`display:block;width:100%;height:100%;`,e.appendChild(this.canvas),this.ctx=this.canvas.getContext(`2d`),this.canvas.addEventListener(`wheel`,this.onWheel.bind(this),{passive:!1}),this.canvas.addEventListener(`click`,this.onClick.bind(this)),this.canvas.addEventListener(`contextmenu`,this.onContextMenu.bind(this)),this.resizeObs=new ResizeObserver(()=>this.render()),this.resizeObs.observe(e)}setTrace(e){this.trace=e;let t=e.signals.reduce((e,t)=>Math.max(e,t.name.length),0);this.nameWidth=Math.max(tk,Math.min(nk,Math.round(t*7.2+48)));let n=wD(e),r=this.container.clientWidth-this.nameWidth-60;this.pxPerUnit=n>0&&r>0?Math.max(.5,Math.min(40,r/n)):4,this.scrollX=0,this.scrollY=0,this.cursorTime=null,this.render()}hasTrace(){return CD(this.trace)}fit(){if(!this.trace||!CD(this.trace))return;let e=wD(this.trace),t=this.container.clientWidth-this.nameWidth-60;e>0&&t>0&&(this.pxPerUnit=Math.max(.5,Math.min(40,t/e))),this.scrollX=0,this.render()}zoomIn(){this.pxPerUnit=Math.min(100,this.pxPerUnit*1.4),this.render()}zoomOut(){this.pxPerUnit=Math.max(.1,this.pxPerUnit/1.4),this.render()}render(){let e=window.devicePixelRatio||1,t=this.container.clientWidth,n=this.container.clientHeight;if(t===0||n===0)return;this.canvas.width=t*e,this.canvas.height=n*e,this.canvas.style.width=`${t}px`,this.canvas.style.height=`${n}px`;let r=this.ctx;if(r.setTransform(e,0,0,e,0,0),!this.trace||!CD(this.trace)){r.fillStyle=uO,r.fillRect(0,0,t,n),r.fillStyle=wO,r.font=`13px system-ui, sans-serif`,r.textAlign=`center`,r.fillText(`No waveform data. Run a timed SV testbench or call sim.dump(timestamp).`,t/2,n/2);return}let{signals:i}=this.trace,a=this.nameWidth,o=wD(this.trace),s=e=>a+e*this.pxPerUnit-this.scrollX;r.fillStyle=uO,r.fillRect(0,0,t,n);for(let e=0;e<i.length;e++){let i=rk+e*ek-this.scrollY;i+ek<rk||i>n||e%2==1&&(r.fillStyle=EO,r.fillRect(a,Math.max(rk,i),t-a,ek))}let c=this.tickInterval(),l=Math.floor(this.scrollX/this.pxPerUnit/c)*c;r.strokeStyle=SO,r.lineWidth=1;for(let e=l;e<=o+c;e+=c){let i=s(e);i<a||i>t||(r.beginPath(),r.moveTo(i,rk),r.lineTo(i,n),r.stroke())}r.save(),r.beginPath(),r.rect(a,rk,t-a,n-rk),r.clip();for(let e=0;e<i.length;e++){let i=rk+e*ek-this.scrollY;i+ek<rk||i>n||this.drawTrace(r,e,i,t,s)}if(r.restore(),this.cursorTime!==null){let e=s(this.cursorTime);e>=a&&e<=t&&(r.strokeStyle=TO,r.lineWidth=1,r.setLineDash([4,3]),r.beginPath(),r.moveTo(e,rk),r.lineTo(e,n),r.stroke(),r.setLineDash([]))}r.strokeStyle=SO,r.lineWidth=1;for(let e=0;e<=i.length;e++){let i=rk+e*ek-this.scrollY;i<rk||i>n||(r.beginPath(),r.moveTo(0,i),r.lineTo(t,i),r.stroke())}r.fillStyle=dO,r.fillRect(0,rk,a,n-rk),r.strokeStyle=SO,r.lineWidth=1,r.beginPath(),r.moveTo(a,0),r.lineTo(a,n),r.stroke(),r.save(),r.beginPath(),r.rect(0,rk,a-1,n-rk),r.clip();let u=this.cursorTime===null?a-16:Math.max(50,a-62);for(let e=0;e<i.length;e++){let t=rk+e*ek-this.scrollY;if(t+ek<rk||t>n)continue;r.strokeStyle=SO,r.beginPath(),r.moveTo(0,t+ek),r.lineTo(a,t+ek),r.stroke();let o=i[e],s=o.kind===`string`||o.kind===`real`||o.width>1;r.fillStyle=CO,r.font=`11px "Fira Code", monospace`,r.textAlign=`right`;let c=s?t+ek/2:t+ek/2+4;if(r.fillText(o.name,a-10,c,u),s){r.fillStyle=wO,r.font=`9px system-ui, sans-serif`,r.textAlign=`right`;let e=o.kind===`string`?`string`:o.kind===`real`?`real`:`[${o.width-1}:0] ${this.getRadix(o.name,o.width)}`;r.fillText(e,a-10,c+11,u)}if(this.cursorTime!==null){let n=TD(this.trace,e,this.cursorTime);if(n){let e=cO(o,n,this.getRadix(o.name,o.width));r.fillStyle=TO,r.font=`9px monospace`,r.textAlign=`left`,r.fillText(e,6,t+ek/2+4,52)}}}r.restore(),r.fillStyle=dO,r.fillRect(0,0,t,rk),r.strokeStyle=SO,r.lineWidth=1,r.beginPath(),r.moveTo(0,rk),r.lineTo(t,rk),r.stroke(),r.fillStyle=xO,r.font=`10px system-ui, sans-serif`,r.textAlign=`center`;for(let e=l;e<=o+c;e+=c){let n=s(e);n<a-20||n>t+20||(r.strokeStyle=xO,r.beginPath(),r.moveTo(n,21),r.lineTo(n,rk),r.stroke(),r.fillText(`${e}`,n,18))}if(this.cursorTime!==null){let e=s(this.cursorTime);e>=a&&e<=t&&(r.fillStyle=TO,r.font=`bold 10px system-ui, sans-serif`,r.textAlign=`center`,r.fillText(`t=${this.cursorTime}`,e,12))}r.fillStyle=this.trace.truncated?_O:wO,r.font=`10px system-ui, sans-serif`,r.textAlign=`center`;let d=this.trace.timescale??`ns`;r.fillText(this.trace.truncated?`${d} (truncated)`:d,a/2,18,a-8)}clear(){this.trace=null,this.render()}destroy(){this.dismissCtxMenu(),this.resizeObs.disconnect(),this.canvas.remove()}drawTrace(e,t,n,r,i){let a=this.trace,o=a.signals[t],s=n+ik,c=n+ek-ik,l=(s+c)/2,u=o.width===1&&o.kind!==`string`&&o.kind!==`real`;if(a.tracks){let n=a.tracks[t];if(!n||n.timestamps.length===0)return;u?this.draw1bitTrack(e,n,s,c,l,r,i):this.drawBusTrack(e,o,n,s,c,l,r,i)}else a.snapshots.length!==0&&(u?this.draw1bit(e,t,s,c,l,r,i):this.drawBus(e,t,s,c,l,r,i))}draw1bitSegment(e,t,n,r,i,a,o,s,c){let l=this.nameWidth;if(i<l||r>c)return;let u=Math.max(l,r),d=Math.min(c+10,i),f=e=>e===`1`?a:e===`0`?o:s;if(t===`x`)e.fillStyle=gO,e.fillRect(u,a,Math.max(1,d-u),o-a),e.strokeStyle=hO,e.lineWidth=1.5,e.beginPath(),e.moveTo(u,a),e.lineTo(d,a),e.moveTo(u,o),e.lineTo(d,o),r>=l&&n!==null&&(e.moveTo(r,a),e.lineTo(r,o)),e.stroke();else{let i=f(t);if(e.strokeStyle=t===`z`?_O:fO,e.lineWidth=1.5,e.beginPath(),r>=l&&n!==null){if(n===`x`)e.moveTo(r,a),e.lineTo(r,o);else{let t=f(n);t!==i&&(e.moveTo(r,t),e.lineTo(r,i))}}e.moveTo(u,i),e.lineTo(d,i),e.stroke()}}drawBusSegment(e,t,n,r,i,a,o,s,c){let l=this.nameWidth;if(i<l||r>c)return;let u=Math.max(l,r),d=Math.min(c+10,i),f=u+(r>=l?ak:0),p=mO,m=pO;t.kind===`string`||t.kind===`real`?(p=bO,m=yO):n.mask!==0n&&((n.mask&n.value)===0n?(p=vO,m=_O):(p=gO,m=hO)),e.fillStyle=p,e.beginPath(),e.moveTo(f,a),e.lineTo(d,a),e.lineTo(d,o),e.lineTo(f,o),e.closePath(),e.fill(),e.strokeStyle=m,e.lineWidth=1,e.beginPath(),e.moveTo(f,a),e.lineTo(d,a),e.stroke(),e.beginPath(),e.moveTo(f,o),e.lineTo(d,o),e.stroke(),r>=l&&(e.beginPath(),e.moveTo(r,s),e.lineTo(r+ak,a),e.stroke(),e.beginPath(),e.moveTo(r,s),e.lineTo(r+ak,o),e.stroke());let h=d-f-4;if(h>18){let r=cO(t,n,this.getRadix(t.name,t.width));e.fillStyle=CO,e.font=`10px "Fira Code", monospace`,e.textAlign=`center`,e.fillText(r,(f+d)/2,s+3,h)}}draw1bitTrack(e,t,n,r,i,a,o){let s=this.scrollX/this.pxPerUnit,c=(this.scrollX+a-this.nameWidth)/this.pxPerUnit,l=Math.max(0,SD(t.timestamps,s)),u=t.timestamps.length,d=l>0?ok(t.values[l-1]??0n,t.masks?.[l-1]??0n):null;for(let s=l;s<u;s++){let l=t.timestamps[s];if(l>c)break;let f=ok(t.values[s]??0n,t.masks?.[s]??0n),p=o(l),m=s+1<u?o(t.timestamps[s+1]):Math.max(p+30,a);this.draw1bitSegment(e,f,d,p,m,n,r,i,a),d=f}}drawBusTrack(e,t,n,r,i,a,o,s){let c=this.scrollX/this.pxPerUnit,l=(this.scrollX+o-this.nameWidth)/this.pxPerUnit,u=Math.max(0,SD(n.timestamps,c)),d=n.timestamps.length;for(let c=u;c<d;c++){let u=n.timestamps[c];if(u>l)break;let f=s(u),p=c+1<d?s(n.timestamps[c+1]):Math.max(f+50,o);this.drawBusSegment(e,t,{value:n.values[c]??0n,mask:n.masks?.[c]??0n,string:n.strings?.[c]},f,p,r,i,a,o)}}draw1bit(e,t,n,r,i,a,o){let{snapshots:s}=this.trace,c=null,l=0;for(;l<s.length;){let u=sk(s[l],t),d=l+1;for(;d<s.length&&sk(s[d],t)===u;)d++;let f=o(s[l].timestamp),p=d<s.length?o(s[d].timestamp):Math.max(f+30,a);this.draw1bitSegment(e,u,c,f,p,n,r,i,a),c=u,l=d}}drawBus(e,t,n,r,i,a,o){let{signals:s,snapshots:c}=this.trace,l=s[t],u=0;for(;u<c.length;){let s=c[u],d=u+1;for(;d<c.length&&ck(l,s,c[d],t);)d++;let f=o(s.timestamp),p=d<c.length?o(c[d].timestamp):Math.max(f+50,a);this.drawBusSegment(e,l,{value:s.values[t]??0n,mask:s.masks?.[t]??0n,string:s.strings?.[t]},f,p,n,r,i,a),u=d}}tickInterval(){let e=60/this.pxPerUnit,t=10**Math.floor(Math.log10(e)),n=e/t;return Math.max(1,(n<=1?1:n<=2?2:n<=5?5:10)*t)}onWheel(e){e.preventDefault();let t=this.nameWidth;if(e.ctrlKey||e.metaKey){let n=this.canvas.getBoundingClientRect(),r=e.clientX-n.left,i=(r-t+this.scrollX)/this.pxPerUnit,a=e.deltaY>0?.8:1.25;this.pxPerUnit=Math.max(.1,Math.min(100,this.pxPerUnit*a)),this.scrollX=i*this.pxPerUnit-(r-t),this.scrollX=Math.max(0,this.scrollX)}else if(e.shiftKey)this.scrollX=Math.max(0,this.scrollX+e.deltaY);else if(this.trace){let t=Math.max(0,this.trace.signals.length*ek-(this.container.clientHeight-rk));this.scrollY=Math.max(0,Math.min(t,this.scrollY+e.deltaY))}this.render()}onClick(e){this.dismissCtxMenu();let t=this.canvas.getBoundingClientRect(),n=e.clientX-t.left;n>this.nameWidth&&(this.cursorTime=Math.max(0,Math.round((n-this.nameWidth+this.scrollX)/this.pxPerUnit)),this.render())}getRadix(e,t){return this.radixMap.get(e)??lO(t)}signalAtY(e){let t=e-this.canvas.getBoundingClientRect().top,n=Math.floor((t-rk+this.scrollY)/ek);return!this.trace||n<0||n>=this.trace.signals.length?-1:n}onContextMenu(e){let t=this.canvas.getBoundingClientRect();if(e.clientX-t.left>this.nameWidth)return;let n=this.signalAtY(e.clientY);if(n<0||!this.trace)return;let r=this.trace.signals[n];if(r.kind===`string`||r.kind===`real`||r.width<=1)return;e.preventDefault(),this.dismissCtxMenu();let i=document.createElement(`div`);i.style.cssText=`
			position: fixed; left: ${e.clientX}px; top: ${e.clientY}px;
			background: #1c2333; border: 1px solid #0f3460; border-radius: 4px;
			padding: 4px 0; z-index: 9999; font-size: 12px; font-family: system-ui, sans-serif;
			box-shadow: 0 4px 12px rgba(0,0,0,0.5); min-width: 100px;
		`;let a=this.getRadix(r.name,r.width);for(let e of iO){let t=document.createElement(`div`);t.textContent=e.label,t.style.cssText=`
				padding: 4px 16px; cursor: pointer; color: ${e.value===a?`#e94560`:`#c9d1d9`};
				font-weight: ${e.value===a?`600`:`400`};
			`,t.addEventListener(`mouseenter`,()=>{t.style.background=`#0f3460`}),t.addEventListener(`mouseleave`,()=>{t.style.background=`transparent`}),t.addEventListener(`click`,()=>{this.radixMap.set(r.name,e.value),this.dismissCtxMenu(),this.render()}),i.appendChild(t)}document.body.appendChild(i),this.ctxMenu=i;let o=()=>{this.dismissCtxMenu(),document.removeEventListener(`click`,o)};setTimeout(()=>document.addEventListener(`click`,o),0)}dismissCtxMenu(){this.ctxMenu&&=(this.ctxMenu.remove(),null)}},uk=`[project]
name    = "playground"
version = "0.1.0"

[build]
clock_type = "posedge"
reset_type = "async_low"
sources    = ["src"]
`,dk=`[simulation]
max_steps = 100
`,fk={adder:{veryl:`module Adder (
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
</div>`;var pk=document.getElementById(`console`),mk=document.getElementById(`run`),hk=document.getElementById(`share`),gk=document.getElementById(`status`),_k=document.getElementById(`examples`),vk=document.getElementById(`run-target`),yk=document.getElementById(`run-args`),bk=document.getElementById(`tab-bar`),xk=document.getElementById(`console-panel`),Sk=document.getElementById(`waveform-panel`),Ck=document.getElementById(`wv-badge`);function $(e,t=``){let n=document.createElement(`span`);t&&(n.className=t),n.textContent=`${e}
`,pk.appendChild(n),pk.scrollTop=pk.scrollHeight}var wk=document.querySelectorAll(`.right-tab`);function Tk(e){for(let t of wk)t.classList.toggle(`active`,t.dataset.tab===e);xk.classList.toggle(`active`,e===`console`),Sk.classList.toggle(`active`,e===`waveform`),e===`waveform`&&Ek.render()}for(let e of wk)e.addEventListener(`click`,()=>Tk(e.dataset.tab));var Ek=new lk(document.getElementById(`waveform-container`)),eA=document.getElementById(`wv-trace-select`),tA=[],nA=null,rA=[],iA=[];function aA(e){iA.length>0&&(tA.push({label:e,trace:{signals:[...rA],snapshots:iA}}),iA=[])}function oA(e){e<0||e>=tA.length||(nA=tA[e].trace,Ek.setTrace(nA),eA.value=String(e))}function sA(e){if(tA.length===0)return;eA.innerHTML=``;for(let e=0;e<tA.length;e++){let t=document.createElement(`option`);t.value=String(e),t.textContent=tA[e].label,eA.appendChild(t)}oA(0);let t=tA.reduce((e,t)=>e+(t.trace.tracks?t.trace.transitionCount??t.trace.tracks.reduce((e,t)=>e+t.timestamps.length,0):t.trace.snapshots.length),0),n=tA.every(e=>e.trace.tracks!==void 0),r=tA.some(e=>e.trace.truncated);Ck.textContent=`${tA.length}`,Ck.classList.add(`visible`),$(`
[vcd] ${tA.length} trace(s), ${t} total ${n?`changes`:`snapshots`}${r?` (truncated at limit)`:``}`,r?`log-warn`:`log-info`),e&&Tk(`waveform`)}document.getElementById(`wv-zoom-in`).addEventListener(`click`,()=>Ek.zoomIn()),document.getElementById(`wv-zoom-out`).addEventListener(`click`,()=>Ek.zoomOut()),document.getElementById(`wv-fit`).addEventListener(`click`,()=>Ek.fit()),eA.addEventListener(`change`,()=>oA(Number(eA.value))),document.getElementById(`wv-download`).addEventListener(`click`,()=>{if(!nA)return;let e=nA.rawVcd??rO(nA),t=new Blob([e],{type:`text/plain`}),n=URL.createObjectURL(t),r=document.createElement(`a`);r.href=n,r.download=function(e){return`${(e.split(/[/\\]/).pop()??``).replace(/\.(?:vcd|fst)$/i,``).replace(/[^a-zA-Z0-9._-]/g,`_`).replace(/^\.+/,``)||`dump`}.vcd`}(nA.filename??eA.selectedOptions[0]?.textContent??`dump`),r.click(),URL.revokeObjectURL(n)});var cA={theme:`celox-dark`,fontSize:13,fontFamily:`'Fira Code', monospace`,minimap:{enabled:!1},scrollBeyondLastLine:!1,automaticLayout:!0,tabSize:4,padding:{top:8}},lA=u;lA.typescriptDefaults.setEagerModelSync(!0);var uA=function(e){return{target:C0(e.ScriptTarget,[`ES2022`,`ES2021`,`ES2020`]),module:C0(e.ModuleKind,[`ES2022`,`ES2020`,`ESNext`]),moduleResolution:C0(e.ModuleResolutionKind,[`Bundler`,`NodeNext`,`Node16`,`NodeJs`,`Node`]),lib:[...w0],allowArbitraryExtensions:!0,esModuleInterop:!0,skipLibCheck:!0,strict:!0,noEmit:!0,rootDirs:[`file:///src`,`file:///test`,`file:///.celox/src`],paths:{"@celox-sim/celox":[`file:///node_modules/@celox-sim/celox/index.d.ts`],"@celox-sim/celox/*":[`file:///node_modules/@celox-sim/celox/*.d.ts`,`file:///node_modules/@celox-sim/celox/dist/*.d.ts`]}}}(lA);lA.typescriptDefaults.setCompilerOptions(uA),lA.javascriptDefaults.setCompilerOptions(uA),lA.typescriptDefaults.setDiagnosticsOptions({noSemanticValidation:!1,noSyntaxValidation:!1});var dA=i.create(document.getElementById(`editor`),{...cA,language:`veryl`,value:``}),fA=new Map,pA=null;function mA(e,t){let r=fA.get(e);if(r)return r.model.setValue(t),r;let a=f0(e)?u0(e)?`systemverilog`:d0(e)?`veryl`:`plaintext`:e.endsWith(`.ts`)||e.endsWith(`.tsx`)?`typescript`:e.endsWith(`.js`)?`javascript`:e.endsWith(`.toml`)?`toml`:`plaintext`,o=n.parse(`file:///${e}`),s=i.createModel(t,a,o),c={path:e,model:s,viewState:null};return fA.set(e,c),(a===`veryl`||a===`systemverilog`)&&s.onDidChangeContent(()=>uj()),c}function hA(e){return fA.get(e)??null}function gA(){for(let e of fA.values())e.model.dispose();fA.clear(),pA=null}function _A(e){let t=fA.get(e);if(t){if(t.model.dispose(),fA.delete(e),pA===e){let e=[...fA.keys()];if(pA=e.length>0?e[e.length-1]:null){let e=fA.get(pA);dA.setModel(e.model),e.viewState&&dA.restoreViewState(e.viewState)}else dA.setModel(null)}yA()}}function vA(e){let t=fA.get(e);if(t){if(pA){let e=fA.get(pA);e&&(e.viewState=dA.saveViewState())}pA=e,dA.setModel(t.model),t.viewState&&dA.restoreViewState(t.viewState),dA.focus(),yA()}}function yA(){bk.innerHTML=``;for(let[e]of fA){let t=document.createElement(`div`);t.className=`tab${e===pA?` active`:``}`;let n=e.lastIndexOf(`/`);if(n>=0){let r=document.createElement(`span`);r.className=`folder`,r.textContent=e.substring(0,n+1),t.appendChild(r),t.appendChild(document.createTextNode(e.substring(n+1)))}else t.textContent=e;let r=document.createElement(`span`);r.className=`tab-close`,r.textContent=`×`,r.title=`Close`,r.addEventListener(`click`,t=>{t.stopPropagation(),_A(e)}),t.appendChild(r),t.addEventListener(`click`,()=>vA(e)),t.addEventListener(`dblclick`,n=>{n.stopPropagation(),SA(e,t)}),bk.appendChild(t)}let e=document.createElement(`div`);e.className=`tab-add`,e.textContent=`+`,e.title=`New file`,e.addEventListener(`click`,wA),bk.appendChild(e),xA()}function bA(e){return/\.test\.[tj]sx?$/.test(e)}function xA(){let e=vk.value;vk.innerHTML=``;let t=[];for(let[e]of fA)bA(e)&&t.push(e);if(t.length>0){let e=document.createElement(`option`);e.value=`*`,e.textContent=`All tests`,vk.appendChild(e);for(let e of t){let t=document.createElement(`option`);t.value=e,t.textContent=e,vk.appendChild(t)}}for(let e of n2(ej())){let t=document.createElement(`option`);t.value=e2(e),t.textContent=`SV TB: ${e}`,vk.appendChild(t)}e&&[...vk.options].some(t=>t.value===e)&&(vk.value=e)}function SA(e,t){let n=document.createElement(`input`);n.className=`tab-rename`,n.value=e;let r=e.lastIndexOf(`/`);t.innerHTML=``,t.appendChild(n),n.focus(),n.setSelectionRange(r+1,e.length);let i=()=>{let t=n.value.trim();t&&t!==e?CA(e,t):yA()};n.addEventListener(`blur`,i),n.addEventListener(`keydown`,e=>{e.key===`Enter`&&(e.preventDefault(),n.blur()),e.key===`Escape`&&(n.removeEventListener(`blur`,i),yA())})}function CA(e,t){if(fA.has(t)){yA();return}let n=fA.get(e);if(!n){yA();return}let r=n.model.getValue(),i=n.viewState,a=pA===e;n.model.dispose(),fA.delete(e);let o=mA(t,r);o.viewState=i,a&&(pA=t,dA.setModel(o.model),o.viewState&&dA.restoreViewState(o.viewState)),yA()}function wA(){let e=document.createElement(`input`);e.className=`tab-rename`,e.value=`src/`,e.placeholder=`path/to/file.veryl or file.sv`;let t=bk.querySelector(`.tab-add`);bk.insertBefore(e,t),e.focus(),e.setSelectionRange(e.value.length,e.value.length);let n=()=>{let t=e.value.trim();t&&!fA.has(t)?(mA(t,``),vA(t)):yA()};e.addEventListener(`blur`,n),e.addEventListener(`keydown`,t=>{t.key===`Enter`&&(t.preventDefault(),e.blur()),t.key===`Escape`&&(e.removeEventListener(`blur`,n),yA())})}lA.typescriptDefaults.addExtraLib(`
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
`,`file:///vitest.d.ts`),lA.typescriptDefaults.addExtraLib(`
interface TimedTestbenchOptions {
  maxSteps?: number;
  fourState?: boolean;
  vcd?: boolean;
  maxVcdBytes?: number;
}
interface TimedTestbenchResult {
  passed: boolean;
  finished: boolean;
  time: number;
  signals: Record<string, string>;
  signalMasks: Record<string, string>;
  output: string[];
  error: string | null;
  vcd: string | null;
  vcdFile: string | null;
}
declare const TimedTestbench: {
  run(top: string, options?: TimedTestbenchOptions): Promise<TimedTestbenchResult>;
};
`,`file:///timed-testbench.d.ts`);var TA=Object.assign({"../../celox/dist/checkpoint.d.ts":`/**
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
//# sourceMappingURL=wasm-edges.d.ts.map`});for(let e of ev(TA))lA.typescriptDefaults.addExtraLib(e.content,e.filePath);var EA=null;function ej(){let e=[];for(let t of fA.values())f0(t.path)&&e.push({path:t.path,content:t.model.getValue(),model:t.model});return e}function tj(){return ej().map(({content:e,path:t})=>({content:e,path:t}))}function nj(){return ej()[0]??null}function rj(){for(let e of ej()){let t=p0(e.content);if(t.length>0)return t[0]}return null}function ij(e){let t=e.replace(/\\/g,`/`);for(let e of ej())if(e.path===t||t.endsWith(`/${e.path}`)||e.path.endsWith(`/${t}`))return e.model;return null}function aj(e){if(e===`*`){let e=[];for(let[t,n]of fA)bA(t)&&e.push({path:t,source:n.model.getValue()});return e}let t=fA.get(e);return t?[{path:e,source:t.model.getValue()}]:[]}function oj(e,t=rj()??`Top`,n,r){EA&&EA.dispose();let i=r||yD(t,e),a=[`veryl`,`sv`,`svh`].map(e=>`
declare module "./${t}.${e}" {
${i}
}

declare module "../src/${t}.${e}" {
${i}
}
`).join(`
`);EA=lA.typescriptDefaults.addExtraLib(a,`file:///celox-sim.d.ts`);let o=m0(t,ej(),n??nj()?.path);for(let e of o)lA.typescriptDefaults.addExtraLib(i,`file:///${e}`)}function sj(e){let t=[],n=/╭─\[(?:[\w./]+):(\d+):(\d+)\]/g,i=/[×✕⚠]\s+(.+)/g,a=[],o;for(;(o=i.exec(e))!==null;)a.push(o[1].trim());let s=(nj()?.content??``).split(`
`),c=0;for(;(o=n.exec(e))!==null;){let e=parseInt(o[1],10),n=parseInt(o[2],10),i=n+1,l=s[e-1];if(l){let e=l.substring(n-1).match(/^\w+/);e&&(i=n+e[0].length)}t.push({severity:r.Error,message:a[c]||`Veryl error`,startLineNumber:e,startColumn:n,endLineNumber:e,endColumn:i}),c++}if(t.length===0&&e.trim()){let n=e.match(/(?:Parse error|Unexpected token):\s*(.+?)(?:\n|$)/);n&&t.push({severity:r.Error,message:n[1],startLineNumber:1,startColumn:1,endLineNumber:1,endColumn:1})}return t}var cj,lj=0;function uj(){clearTimeout(cj);let e=++lj;cj=setTimeout(async()=>{xA();let t=nj(),n=t?.model??null,a=tj();if(pj&&a.length>0)try{let t=JSON.parse(await fj.genTsFromSourceLatest(a));if(e!==lj)return;let o=rj(),s=t.modules?.find(e=>e.moduleName===o)??t.modules?.[0];s?.ports&&oj(bD(s.ports),s.moduleName,s.sourceFile,u0(s.sourceFile??``)?s.dtsContent:void 0);{let e=e=>({severity:e.severity===`error`?r.Error:r.Warning,message:e.message+(e.help?`
${e.help}`:``)+(e.url?`
${e.url}`:``),startLineNumber:e.line,startColumn:e.column,endLineNumber:e.endLine??e.line,endColumn:e.endColumn??e.column+1}),a=(t.warnings||[]).flatMap(e=>sj(e)).map(e=>({...e,severity:r.Warning})),o=new Map;for(let r of t.diagnostics||[]){let t=typeof r.file==`string`&&ij(r.file)||n;if(!t)continue;let i=o.get(t)??[];i.push(e(r)),o.set(t,i)}n&&a.length>0&&o.set(n,[...o.get(n)??[],...a]);for(let e of ej())i.setModelMarkers(e.model,`veryl`,o.get(e.model)??[])}return}catch(t){if(e!==lj)return;if(n){let e=sj(t.message||String(t));i.setModelMarkers(n,`veryl`,e)}}if(e===lj&&t){let e=function(e){return u0(e.path)?S0(e.content):xD(e.content)}(t);Object.keys(e).length>0&&oj(e)}},500)}var dj=uj,fj=new l0,pj=!1;om(_g),om(fg);var mj=em;function hj(e,t){if(!t.vcd)return;let n=gD(t.vcd);t.vcdFile&&(n.filename=t.vcdFile),CD(n)?tA.push({label:e,trace:n}):n.truncated&&$(`[vcd] waveform reached limit before recording any changes`,`log-warn`)}function gj(e){for(let t of e)$(t,/^(?:Error|Fatal):/.test(t)?`log-error`:/^Warning:/.test(t)?`log-warn`:/^Info:/.test(t)?`log-info`:``)}async function _j(){pk.innerHTML=``,mk.disabled=!0,gk.textContent=`Compiling…`,rA=[],iA=[],tA=[],nA=null,Ek.clear(),eA.innerHTML=``,Ck.classList.remove(`visible`),Ck.textContent=``;let e=vk.value;if(!e){$(`[error] No test file or SV module selected`,`log-error`),gk.textContent=`Error`,mk.disabled=!1;return}let t=yk.value.trim(),n=t2(e);if(n!==null){try{let e=tj();if(e.length===0)throw Error(`No HDL source file found`);let r=r2(t);gk.textContent=`Running…`;let i=performance.now(),a=await fj.runTimedTestbench(e,n,r),o=performance.now(),s=JSON.parse(a);$(`[sv-tb] ${n} (${r.fourState?`4-state`:`2-state`}) — t=${s.time} (${(o-i).toFixed(0)}ms)`,`log-info`),Array.isArray(s.output)&&s.output.length>0&&gj(s.output);let c=s.passed&&!s.error;c?($(`   PASS  ${n}`,`log-success`),$(`
Tests       1 passed (1)
Time        ${(o-i).toFixed(0)}ms`,`log-success`),gk.textContent=`Done`):($(`   FAIL  ${n}`,`log-error`),s.error?$(`         ${s.error}`,`log-error`):s.finished||$(`         Testbench did not reach $finish`,`log-error`),$(`
Tests       1 failed (1)
Time        ${(o-i).toFixed(0)}ms`,`log-error`),gk.textContent=`1 failed`),hj(n,s),sA(c)}catch(e){$(`[error] ${e.message}`,`log-error`),gk.textContent=`Error`}finally{mk.disabled=!1}return}let r=aj(e);if(r.length===0)$(`[error] No test files found`,`log-error`),gk.textContent=`Error`,mk.disabled=!1;else try{let e=tj();if(e.length===0)throw Error(`No HDL source file found`);let n=r.some(({source:e})=>/\b(?:Simulator|Simulation)\b/.test(e)),i=null,a=null,o,s=null;if(n){let t=rj();if(!t)throw Error(`No module found in HDL source`);let n=performance.now();s=await(async()=>{try{return JSON.parse(await fj.genTsFromSource(e))}catch{return null}})(),[i,a]=await Promise.all([fj.compile(e,t,{fourState:!1}),fj.compile(e,t,{fourState:!0})]),o=Object.values(i.layout).some(e=>e.type_kind===`string`)?(await l(async()=>{let{WasmRuntimeHeap:e}=await import(`./celox-wasm-loader-UQbz3Vnw.js`);return{WasmRuntimeHeap:e}},__vite__mapDeps([21,22]))).WasmRuntimeHeap:void 0,$(`[compile] ${(performance.now()-n).toFixed(0)}ms — ${Object.keys(i.layout).length} signals, ${Object.keys(i.events).length} events`,`log-success`)}let c=(e,t,n)=>{rA.length===0&&rA.push(...t),iA.push({timestamp:e,values:n})},u=e=>{let t=e?.fourState===!0?a:i;if(!t)throw Error(`Simulator was not compiled for this run`);return t},d=(s?.modules||[]).map(e=>e.moduleName).filter(Boolean);if(d.length===0)for(let e of ej())d.push(...p0(e.content));let f={create(e,t){return dy(u(t),c,o?new o:void 0)}},p={create(e,t){return fy(u(t),c,o?new o:void 0)}},m=``,h={async run(t,n){let r=await fj.runTimedTestbench(e,t,{...n,vcd:n?.vcd??!0}),i=JSON.parse(r);return Array.isArray(i.output)&&i.output.length>0&&gj(i.output),hj(m?`${m} (${t})`:t,i),i}},g={};for(let e of d)g[e]={__celox_module:!0,name:e};let _={log:(...e)=>$(e.map(String).join(` `)),warn:(...e)=>$(e.map(String).join(` `),`log-warn`),error:(...e)=>$(e.map(String).join(` `),`log-error`),info:(...e)=>$(e.map(String).join(` `),`log-info`)},ee=null;if(t){let e=t.match(/(?:--grep|-t)\s+(?:"([^"]+)"|'([^']+)'|(\S+))/);e&&(ee=new RegExp(e[1]||e[2]||e[3],`i`))}let v=[];gk.textContent=`Running…`;for(let{path:e,source:t}of r){let n=lD(t,e),r=[];function i(e,t){r.push(e),t(),r.pop()}function a(t,n){v.push({name:t,fn:n,suite:[...r],file:e})}a.skip=(e,t)=>{},i.skip=(e,t)=>{};let o=[`describe`,`it`,`test`,`expect`,`beforeEach`,`afterEach`,`Simulator`,`Simulation`,`TimedTestbench`,`FourState`,`X`,`Z`,`console`,...d],s=[i,a,a,mj,()=>{},()=>{},f,p,h,rv,tv,nv,_,...d.map(e=>g[e])];Function(...o,n)(...s)}let te=ee?v.filter(e=>{let t=[...e.suite,e.name].join(` > `);return ee.test(t)}):v,y=0,ne=0,re=v.length-te.length,ie=``,ae=performance.now();for(let e of te){e.file!==ie&&($(`
 ${e.file}`,`log-info`),ie=e.file);let t=[...e.suite,e.name].join(` > `);m=t,iA=[];try{await e.fn(),y++,$(`   PASS  ${t}`,`log-success`)}catch(e){ne++,$(`   FAIL  ${t}`,`log-error`),$(`         ${e.message}`,`log-error`)}finally{m=``}aA(t)}let oe=performance.now();$(``,``);let se=[],ce=new Set(te.map(e=>e.file));ne>0&&se.push(`${ce.size} files`);let le=[];y>0&&le.push(`${y} passed`),ne>0&&le.push(`${ne} failed`),re>0&&le.push(`${re} skipped`),$([`Test Files  ${ce.size} files`,`Tests       ${le.join(`, `)} (${v.length})`,`Time        ${(oe-ae).toFixed(0)}ms`].join(`
`),ne>0?`log-error`:`log-success`),gk.textContent=ne>0?`${ne} failed`:`Done`,sA(ne===0)}catch(e){$(`[error] ${e.message}`,`log-error`),gk.textContent=`Error`}finally{mk.disabled=!1}}var vj=function(){let e=0,t=()=>{let t=++e;return()=>t===e},n=()=>{e++};return{begin:t,invalidate:n,async loadHash(e,r,i=wy){if(!e.startsWith(`#share=`))return n(),!1;let a=t(),o=await i(e);return a()?o?(r.onApply(o),!0):(r.onInvalid?.(),!1):!1}}}();function yj(e){let t=i2[e];if(t){vj.invalidate(),gA(),mA(`Veryl.toml`,uk),mA(`celox.toml`,dk);for(let e of t.files)mA(e.path,e.content);t.testbench===void 0?t.files.length>0&&(vA(t.files[0].path),vk.value=e2(t.top)):(mA(`test/${e}.test.ts`,t.testbench),vA(`test/${e}.test.ts`),vk.value=`*`),uj();return}let n=Ey[e];if(n){vj.invalidate(),gA(),mA(`Veryl.toml`,uk),mA(`celox.toml`,dk),mA(n.sourcePath,n.source),mA(`test/${e}.test.ts`,n.testbench),vA(`test/${e}.test.ts`),vk.value=`*`,uj();return}let r=fk[e];if(!r)return;vj.invalidate();let i=p0(r.veryl)[0]??e.charAt(0).toUpperCase()+e.slice(1),a=e;gA(),mA(`Veryl.toml`,r.verylToml??uk),mA(`celox.toml`,r.celoxToml??dk),mA(`src/${i}.veryl`,r.veryl),mA(`test/${a}.test.ts`,r.testbench),vA(`test/${a}.test.ts`),vk.value=`*`,uj()}function bj(){let e={};for(let[t,n]of fA)e[t]=n.model.getValue();let t={v:1,files:e};return pA&&Object.hasOwn(e,pA)&&(t.active=pA),vk.value&&vk.value!==`*`&&(t.target=vk.value),yk.value.trim()&&(t.args=yk.value),t}function xj(e){gA();for(let[t,n]of Object.entries(e.files))mA(t,n);let t=Object.keys(e.files)[0],n=e.active&&fA.has(e.active)?e.active:t;n?vA(n):yA(),vk.value=function(e,t){return e&&t.includes(e)?e:t.includes(`*`)?`*`:t[0]??`*`}(e.target,[...vk.options].map(e=>e.value)),yk.value=e.args??``,_k.value=``,uj()}var Sj=null;async function Cj(){try{let e=vj.begin(),t=await Cy(bj());if(!e())return;let n=`${window.location.origin}${window.location.pathname}${t}`;window.history.replaceState(null,``,t);let r=!1;if(navigator.clipboard?.writeText)try{await navigator.clipboard.writeText(n),r=!0}catch{r=!1}hk.textContent=r?`Copied!`:`Link updated`,Sj!==null&&window.clearTimeout(Sj),Sj=window.setTimeout(()=>{hk.textContent=`Share`,Sj=null},1800),$(r?`Shareable playground link copied to clipboard.`:`Updated the page URL with a shareable playground link.`,`log-info`)}catch(e){$(`Could not create share link: ${e instanceof Error?e.message:String(e)}`,`log-error`)}}async function wj(e){await vj.loadHash(e,{onApply:xj,onInvalid:()=>{$(`Ignoring invalid or truncated share link in URL.`,`log-error`)}})}var Tj=new Set([...Object.keys(fk),...Object.keys(Ey),...Object.keys(i2)]);_k.addEventListener(`change`,()=>{_k.value&&(yj(_k.value),window.location.hash.startsWith(`#share=`)&&window.history.replaceState(null,``,`${window.location.pathname}${window.location.search}`))}),mk.addEventListener(`click`,_j),hk.addEventListener(`click`,()=>{Cj()}),window.addEventListener(`hashchange`,()=>{wj(window.location.hash)}),document.addEventListener(`keydown`,e=>{(e.ctrlKey||e.metaKey)&&e.key===`Enter`&&!mk.disabled&&_j()});var Ej=function(e,t){let n=new URLSearchParams(e).get(`example`);return n&&t.has(n)?n:null}(window.location.search,Tj)??`adder`;yj(Ej),_k.value=Ej,window.location.hash.startsWith(`#share=`)&&wj(window.location.hash),dj(),function(){function e(t){if(typeof t==`string`)return t;if(!t||typeof t.messageText!=`string`)return``;let n=Array.isArray(t.next)?t.next.map(t=>e(t)).filter(Boolean).join(`
`):``;return n?`${t.messageText}
${n}`:t.messageText}globalThis.__CELOX_PLAYGROUND_TEST_API__={loadExample:yj,setFileContent(e,t){let n=hA(e);if(!n)throw Error(`File not found: ${e}`);n.model.setValue(t)},getModelMarkers(e){let t=hA(e);if(!t)throw Error(`File not found: ${e}`);return i.getModelMarkers({resource:t.model.uri}).map(e=>({code:typeof e.code==`object`?e.code.value:e.code,message:e.message,severity:e.severity,startLineNumber:e.startLineNumber,startColumn:e.startColumn,endLineNumber:e.endLineNumber,endColumn:e.endColumn}))},async getTypeScriptDiagnostics(t){let n=hA(t);if(!n)throw Error(`File not found: ${t}`);let i=await(await lA.getTypeScriptWorker())(n.model.uri),a=n.model.uri.toString(),[o,s,c]=await Promise.all([i.getSemanticDiagnostics(a),i.getSyntacticDiagnostics(a),i.getSuggestionDiagnostics(a)]);return[...o,...s,...c].map(t=>{let i=typeof t.start==`number`?t.start:0,a=typeof t.length==`number`?t.length:0,o=n.model.getPositionAt(i),s=n.model.getPositionAt(i+a);return{code:t.code,message:e(t.messageText),severity:r.Error,startLineNumber:o.lineNumber,startColumn:o.column,endLineNumber:s.lineNumber,endColumn:s.column}})},getTypeScriptFilePaths(){return[...fA.keys()].filter(e=>e.endsWith(`.ts`)||e.endsWith(`.tsx`))},getStatusText(){return gk.textContent??``}}}(),async function(){try{await fj.ready,pj=!0,gk.textContent=`Ready`,mk.disabled=!1,dj()}catch(e){gk.textContent=`Failed`,$(`[error] Failed to load WASM: ${e.message}`,`log-error`)}}();