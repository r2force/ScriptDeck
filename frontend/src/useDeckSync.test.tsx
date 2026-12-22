// @vitest-environment jsdom
// Прямые тесты хука синхронизации панели `useDeckSync` (шаг 1 разбиения Deck.tsx):
// ревизия файла отдельно от версии схемы, запись только по изменениям, `flush()`
// сбрасывает debounce и ждёт подтверждения, отказ записи и откат к снимку.
import {afterEach,describe,expect,it,vi} from 'vitest'
import '@testing-library/jest-dom/vitest'
import {cleanup,renderHook,act} from '@testing-library/react'

const invokeMock=vi.fn()
vi.mock('@tauri-apps/api/core',()=>({invoke:(...a:unknown[])=>invokeMock(...a)}))
vi.mock('@tauri-apps/plugin-dialog',()=>({open:vi.fn(),confirm:vi.fn().mockResolvedValue(true)}))

const b1={id:'11111111-1111-1111-1111-111111111111',name:'Бэкап',icon:0,color:0,shell:'powershell',command:'Write-Output hi',workingDir:'.',timeoutSeconds:300,confirm:false,cron:null,enabled:true,elevated:false}
const sleep=(ms:number)=>new Promise(r=>setTimeout(r,ms))
const puts=()=>invokeMock.mock.calls.filter(c=>c[0]==='put_deck')
const gets=()=>invokeMock.mock.calls.filter(c=>c[0]==='get_deck')

function fakeBackend(){
  let stored={version:1,revision:7,columns:4,rows:2,buttonSize:100,buttons:[{...b1}]}
  let failWith:string|null=null
  const invoke=(cmd:string,args?:unknown):Promise<unknown>=>{
    if(cmd==='get_deck')return Promise.resolve({deck:structuredClone(stored),recovered:false})
    if(cmd==='put_deck'){
      const d=(args as {deck:typeof stored}).deck!
      if(d.revision!==stored.revision)return Promise.reject('Панель изменена в другом окне')
      if(failWith)return Promise.reject(failWith)
      stored={...structuredClone(d),revision:stored.revision+1}
      return Promise.resolve(stored.revision)
    }
    return Promise.resolve(1)
  }
  return {
    invoke,
    fail:(m:string|null)=>{failWith=m},
    externalWrite:()=>{stored={...stored,revision:stored.revision+3,columns:6}},
  }
}

async function mountSync(invoke:(cmd:string,args?:unknown)=>Promise<unknown>){
  vi.resetModules()
  Object.defineProperty(window,'__TAURI_INTERNALS__',{value:{},configurable:true})
  invokeMock.mockImplementation(invoke)
  const {useDeckSync}=await import('./useDeckSync')
  const notices:string[]=[]
  const onNotice=vi.fn((m:string)=>{notices.push(m)})
  const view=renderHook(()=>useDeckSync(onNotice))
  await act(async()=>{await sleep(20)})
  return {...view,onNotice,notices}
}

afterEach(()=>{
  cleanup()
  localStorage.clear()
  invokeMock.mockReset()
  delete (window as Window & {__TAURI_INTERNALS__?:unknown}).__TAURI_INTERNALS__
})

describe('useDeckSync',()=>{
  it('гидратируется без записи, сохраняет ревизию файла и flush возвращает ревизию записи',async()=>{
    const fake=fakeBackend()
    const {result}=await mountSync(fake.invoke)

    expect(result.current.loaded).toBe(true)
    expect(result.current.items.map(i=>i.name)).toEqual(['Бэкап'])
    expect(result.current.grid).toEqual({cols:4,rows:2,buttonSize:100})
    await act(async()=>{await sleep(350)})
    expect(puts()).toHaveLength(0)

    act(()=>{result.current.setCols(5)})
    let revisionPromise:Promise<number>|undefined
    await act(async()=>{
      revisionPromise=result.current.flush()
      await revisionPromise
    })
    expect(await revisionPromise!).toBe(8)
    await act(async()=>{await sleep(350)})
    // Несмотря на вызов flush до истечения debounce, запись одна и с ревизией файла (7), не версии схемы (1).
    expect(puts()).toHaveLength(1)
    expect(puts()[0][1]).toMatchObject({deck:{version:1,revision:7,columns:5}})
  })

  it('flush ждёт задержанную запись и не пускает вторую через таймер debounce',async()=>{
    const fake=fakeBackend()
    let release:()=>void=()=>{}
    let firstPut=true
    const delayed=(cmd:string,args?:unknown):Promise<unknown>=>{
      if(cmd==='put_deck'&&firstPut){
        firstPut=false
        return new Promise(res=>{release=()=>{Promise.resolve(fake.invoke(cmd,args)).then(res)}})
      }
      return fake.invoke(cmd,args)
    }
    const {result}=await mountSync(delayed)

    const flushPromise: {p:Promise<number>|null}={p:null}
    act(()=>{result.current.setButtonSize(120)})
    await act(async()=>{
      flushPromise.p=result.current.flush()
    })
    expect(puts()).toHaveLength(1)

    let settled=false
    void flushPromise.p!.then(()=>{settled=true})
    await act(async()=>{await sleep(50)})
    expect(settled).toBe(false)

    await act(async()=>{release();await sleep(20)})
    await expect(flushPromise.p).resolves.toBe(8)
    await act(async()=>{await sleep(350)})
    expect(puts()).toHaveLength(1)
  })

  it('ошибка конфликта попадает в saveError/conflict и notice, а discardChanges откатывает снимок локально',async()=>{
    const fake=fakeBackend()
    const {result,notices}=await mountSync(fake.invoke)
    fake.fail('занято')

    act(()=>{result.current.setCols(6)})
    await act(async()=>{
      await result.current.flush().catch(()=>undefined)
    })
    expect(result.current.saveError).toBeTruthy()
    expect(notices.some(m=>m.startsWith('Не удалось сохранить панель:'))).toBe(true)

    fake.fail(null)
    fake.externalWrite() // другой писатель сдвинул ревизию на диске
    act(()=>{result.current.setCols(3)})
    await act(async()=>{
      await result.current.flush().catch(()=>undefined)
    })
    expect(result.current.conflict).toBe(true)
    expect(result.current.items[0].name).toBe('Бэкап')

    await act(async()=>{result.current.discardChanges()})
    expect(result.current.saveError).toBeNull()
    expect(result.current.conflict).toBe(false)
    expect(result.current.grid.cols).toBe(4)

    // reload забирает ревизию и сетку с диска, после чего новые правки снова сохраняются.
    const getBefore=gets().length
    await act(async()=>{result.current.reload()})
    await act(async()=>{await sleep(20)})
    expect(gets().length).toBe(getBefore+1)
    expect(result.current.grid.cols).toBe(6)

    act(()=>{result.current.setCols(5)})
    await act(async()=>{
      await result.current.flush()
    })
    expect(puts().at(-1)?.[1]).toMatchObject({deck:{revision:10,columns:5}})
  })
})
