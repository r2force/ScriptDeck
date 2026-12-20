export default function Chip(){
const path='M-94 -7 L-12 -49 Q0 -55 12 -49 L94 -7 Q107 0 94 7 L12 49 Q0 55 -12 49 L-94 7 Q-107 0 -94 -7Z'
return <svg aria-hidden="true" className="chip" viewBox="0 0 420 240" fill="none" stroke="#1c1c1b" strokeWidth="2.3" strokeLinejoin="round" strokeLinecap="round">
{[1,-1].map(i=><g key={i} transform={`translate(210 122) scale(${i} 1)`} strokeWidth="1.4">
<path d="M48 4l72 -37v-21l47 -24M60 16l91 -46h28l40 -20M60 37l69 35h34l42 22M76 21l47 24h27l26 13M29 -30l45 -23v-22l51 -26"/>
{[[167,-78],[179,-30],[163,72],[176,58],[74,-75]].map(([x,y])=><circle key={x} cx={x} cy={y} r="3.8" fill="#fff9df"/>)}
</g>)}
<g transform="translate(210 164)"><path d={path} stroke="none" fill="#dcac21" transform="translate(5 9)"/></g>
{[150,114,78].map((y,i)=><g key={i} transform={`translate(210 ${y})`}>
<path d="M-100.5 0v15q0 4 6.5 7l82 42q12 6 24 0l82 -42q6.5 -3 6.5 -7V0Z" fill={i===2?'#ffbf22':'#fcfaf2'}/>
<path d="M0 53v14q6 0 12 -3l82 -42q6.5 -3 6.5 -7V0Z" fill={i===2?'#eba814':'#222220'}/>
<path d={path} fill={['#ebe9dc','#fffdf6','#ffdb40'][i]}/>
{[0,1,2].map(n=><path key={n} d={`M${-82+n*7} ${20+n*3.55}v4`} />)}
{[0,1].map(n=><path key={n} d={`M${62+n*13} ${44-n*6.65}l6 -3`} stroke={i===2?'#222':'#ffdd50'}/>)}
</g>)}
<g transform="matrix(1 .51 -1 .51 210 78)" stroke="none" fill="#20201e"><rect x="-36" y="-34" width="72" height="68" rx="13"/><path d="M-19 -14l14 14 -14 14M2 14h17" stroke="#ffdf52" strokeWidth="6"/></g>
{[[71,103],[331,185],[360,81],[104,44],[55,183],[267,29]].map(([x,y])=><path key={x} d={`M${x-4} ${y}h8m-4 -4v8`} strokeWidth="1.6"/>)}
</svg>}
