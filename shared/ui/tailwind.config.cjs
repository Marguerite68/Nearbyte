const {heroui} = require('@heroui/react');
const path=require('node:path');
const themeDir=path.dirname(require.resolve('@heroui/theme',{paths:[path.dirname(require.resolve('@heroui/react'))]}));
module.exports={content:[path.join(__dirname,'src/**/*.{ts,tsx}'),path.join(themeDir,'**/*.{js,ts,jsx,tsx}')],theme:{extend:{colors:{brand:'#0071e3'}}},darkMode:'class',plugins:[heroui({themes:{light:{colors:{primary:{DEFAULT:'#0071e3',foreground:'#fff'},success:'#16a34a',danger:'#dc2626',foreground:'#1d1d1f',background:'#ffffff',default:{DEFAULT:'#d2d2d7',foreground:'#1d1d1f'}}}}})]};
