// @vitest-environment jsdom
import {afterEach,describe,expect,it} from 'vitest'
import '@testing-library/jest-dom/vitest'
import {cleanup,render} from '@testing-library/react'
import type {MutableRefObject} from 'react'
import {Pad,colors} from './panel'
import type {Item} from './panel'

const item:Item={id:1,nativeId:'b-1',name:'Цветная',icon:0,color:3,shell:'PowerShell',command:'Get-Date',cron:'',active:false,timeout:300,dir:'.',ask:false,elevated:false}

afterEach(()=>cleanup())

describe('цвет карточки берётся из button.color',()=>{
  it('Pad использует item.color, а не номер значка, и держит запасной цвет при выходе за диапазон',()=>{
    const dragging:MutableRefObject<number>={current:-1}
    const props={index:0,count:1,edit:false,dragging,onStart:()=>{},onEdit:()=>{},onMove:()=>{}}
    const {container}=render(<Pad item={item} {...props}/>)
    const pad=container.querySelector('.pad') as HTMLElement
    expect(pad.style.getPropertyValue('--c')).toBe(colors[3])
    expect(pad.style.getPropertyValue('--c')).not.toBe(colors[0])

    cleanup()
    const outOfRange={...item,icon:2,color:99}
    const second=render(<Pad item={outOfRange} {...props}/>)
    expect((second.container.querySelector('.pad') as HTMLElement).style.getPropertyValue('--c')).toBe(colors[0])
  })
})
