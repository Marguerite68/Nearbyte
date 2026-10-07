const {heroui} = require('@heroui/react');
const path=require('node:path');
const themeDir=path.dirname(require.resolve('@heroui/theme',{paths:[path.dirname(require.resolve('@heroui/react'))]}));
module.exports={content:[path.join(__dirname,'src/**/*.{ts,tsx}'),path.join(themeDir,'**/*.{js,ts,jsx,tsx}')],theme:{extend:{colors:{brand:'#5158E8'}}},darkMode:'class',plugins:[heroui({themes:{light:{colors:{primary:{DEFAULT:'#5158E8',foreground:'#fff'}}}}})]};
