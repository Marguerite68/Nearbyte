const {heroui}=require('@heroui/react');
const plugin=require('tailwindcss/plugin');
const path=require('node:path');
const {tokens,variables}=require('./design-tokens.cjs');
const {color}=tokens;
const themeDir=path.dirname(require.resolve('@heroui/theme',{paths:[path.dirname(require.resolve('@heroui/react'))]}));
module.exports={
  content:[path.join(__dirname,'src/**/*.{ts,tsx}'),path.join(themeDir,'**/*.{js,ts,jsx,tsx}')],
  darkMode:'class',
  theme:{extend:{fontFamily:{sans:[tokens.font.family]}}},
  plugins:[heroui({defaultTheme:'dark',themes:{dark:{colors:{
    background:color.page,foreground:color.ink,focus:color.ink,
    primary:{DEFAULT:color.ink,foreground:color['on-white']},
    secondary:{DEFAULT:color.key,foreground:color.ink},
    success:{DEFAULT:color.ink,foreground:color['on-white']},
    warning:{DEFAULT:color.ink,foreground:color['on-white']},
    danger:{DEFAULT:color.ink,foreground:color['on-white']},
    default:{DEFAULT:color.key,foreground:color.ink},
    content1:color.sheet,content2:color.key,content3:color.lift,content4:color.lift,
  }}}}),plugin(({addBase})=>addBase({':root':variables}))],
};
