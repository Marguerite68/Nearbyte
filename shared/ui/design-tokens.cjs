/** Onyx Chapters. Single source for CSS variables and the HeroUI theme. */
const tokens = {
  color: {
    page: '#000000', sheet: '#17171A', key: '#2E2E31', lift: '#3D3C41',
    ink: '#FFFFFF', 'ink-2': '#B8B7BC', 'ink-3': '#77767B', 'on-white': '#000000',
    'scrim-badge': 'rgba(0,0,0,0.72)', 'scrim-control': 'rgba(0,0,0,0.30)',
    'scrim-modal': 'rgba(0,0,0,0.50)', 'nav-edge': 'rgba(255,255,255,0.08)',
    'hue-ink': 'rgba(255,255,255,0.68)',
  },
  radius: {badge:'5px',thumb:'10px',key:'13px',step:'16px',row:'19px',now:'20px',tile:'22px',stage:'24px',card:'30px',full:'9999px'},
  font: {family:'-apple-system, BlinkMacSystemFont, "SF Pro Display", "SF Pro Text", "PingFang SC", sans-serif'},
  text: {caps:'10.5px',label:'11px',meta:'12px',subtitle:'13px',button:'15.5px',row:'16px',section:'17px',part:'19px',stage:'26px',tile:'30px',title:'32px',hero:'64px'},
  weight: {medium:'500',semibold:'600',bold:'700',heavy:'800'},
  space: {'1':'2px','2':'4px','3':'6px','4':'8px','5':'10px','6':'12px','7':'14px','8':'16px','9':'20px','10':'24px','11':'32px','12':'40px','13':'48px'},
  size: {rail:'4px','rail-gap':'4px',key:'46px',disc:'40px',primary:'72px','content-max':'1040px','page-gutter':'40px'},
  motion: {fast:'150ms',base:'220ms',ease:'cubic-bezier(0.28,0,0.22,1)'},
};

const variables = Object.fromEntries(Object.entries(tokens).flatMap(([group,values]) =>
  Object.entries(values).map(([name,value]) => [`--${group}-${name}`,value])
));
module.exports = {tokens,variables};
