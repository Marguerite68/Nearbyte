import {File,FileArchive,FileImage,FileText,Folder,Music2,Film} from 'lucide-react';

/** File marks describe real queue/transfer content; no decorative cover art. */
export function FileMark({name,isDirectory=false,large=false}:{name:string;isDirectory?:boolean;large?:boolean}) {
  const ext=name.includes('.')?name.split('.').pop()?.toUpperCase():'';
  const Icon=isDirectory?Folder:/^(PNG|JPE?G|GIF|WEBP|HEIC|SVG)$/.test(ext||'')?FileImage:/^(ZIP|RAR|7Z|TAR|GZ)$/.test(ext||'')?FileArchive:/^(MP3|WAV|FLAC|M4A)$/.test(ext||'')?Music2:/^(MOV|MP4|AVI|MKV)$/.test(ext||'')?Film:/^(PDF|DOCX?|TXT|MD)$/.test(ext||'')?FileText:File;
  return <span className={`file-mark ${large?'file-mark-large':''}`} aria-hidden="true"><Icon size={large?30:22}/>{!isDirectory&&ext&&ext.length<=5&&<small>{ext}</small>}</span>;
}

export function NotchedRail({value,segments=6,label,className=''}:{value:number;segments?:number;label:string;className?:string}) {
  const progress=Math.max(0,Math.min(100,value));
  return <div className={`notched-rail ${className}`} role="progressbar" aria-label={label} aria-valuenow={progress} aria-valuemin={0} aria-valuemax={100}>
    {Array.from({length:segments},(_,index)=><span key={index}><i style={{width:`${Math.max(0,Math.min(100,progress*segments-index*100))}%`}}/></span>)}
  </div>;
}
