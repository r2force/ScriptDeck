// @vitest-environment jsdom
// Порядок событий подтверждений и запуска в `useRuns` (шаг 2 A-02): инвариант 8.
import {afterEach,describe,expect,it,vi} from 'vitest'
import '@testing-library/jest-dom/vitest'
import {cleanup,renderHook,act} from '@testing-library/react'

const invokeMock=vi.fn()
const confirmMock=vi.fn()
vi.mock('@tauri-apps/api/core',()=>({invoke:(...a:unknown[])=>invokeMock(...a)}))
vi.mock('@tauri-apps/plugin-dialog',()=>({confirm:(...a:unknown[])=>confirmMock(...a)}))

function deferred<T>(){
  let resolve!:(value:T)=>void
  let reject!:(reason:unknown)=>void
  const promise=new Promise<T>((res,rej)=>{resolve=res;reject=rej})
  return {promise,resolve,reject}
}

const item={
  id:1,name:'Очистка диска',icon:0,color:0,shell:'PowerShell' as const,command:'Write-Output ok',
  dir:'.',timeout:60,ask:true,elevated:false,active:false,cron:'',
}

async function mountRuns(flushImpl:()=>Promise<number>=()=>Promise.resolve(5)){
  vi.resetModules()
  Object.defineProperty(window,'__TAURI_INTERNALS__',{value:{},configurable:true})
  const {useRuns}=await import('./useRuns')
  const onNotice=vi.fn()
  const view=renderHook(()=>useRuns({flush:flushImpl,onNotice}))
  return {...view,onNotice}
}

afterEach(()=>{
  cleanup()
  invokeMock.mockReset()
  confirmMock.mockReset()
  delete (window as Window & {__TAURI_INTERNALS__?:unknown}).__TAURI_INTERNALS__
})

describe('useRuns: порядок событий ask и start',()=>{
  it('пока подтверждение открыто, повторный ask не зовёт диалог второй раз, а после ответа работает снова',async()=>{
    const first=deferred<boolean>()
    confirmMock.mockReturnValueOnce(first.promise).mockResolvedValueOnce(true)
    const {result}=await mountRuns()

    let p1!:Promise<boolean>
    let p2!:Promise<boolean>
    act(()=>{
      p1=result.current.ask('Первый вопрос')
      p2=result.current.ask('Второй вопрос')
    })
    await expect(p2).resolves.toBe(false)
    expect(confirmMock).toHaveBeenCalledTimes(1)

    await act(async()=>{first.resolve(true)})
    await expect(p1).resolves.toBe(true)

    await expect(result.current.ask('Третий вопрос')).resolves.toBe(true)
    expect(confirmMock).toHaveBeenCalledTimes(2)
  })

  it('отказ плагина подтверждения не роняет хук: возвращает false, пишет notice и освобождает блокировку',async()=>{
    confirmMock.mockRejectedValueOnce(new Error('диалог недоступен')).mockResolvedValueOnce(false)
    const {result,onNotice}=await mountRuns()

    let rejectedResult=true
    await act(async()=>{rejectedResult=await result.current.ask('Вопрос')})
    expect(rejectedResult).toBe(false)
    expect(onNotice).toHaveBeenCalledWith(expect.stringContaining('Не удалось показать подтверждение:'))

    // После сбоя пользователь может ответить на новый диалог сам (даже «нет»).
    await expect(result.current.ask('Повтор вопроса')).resolves.toBe(false)
    expect(confirmMock).toHaveBeenCalledTimes(2)
  })

  it('двойной запуск кнопки с подтверждением до ответа вызывает run_button один раз, а отказ flush отменяет запуск',async()=>{
    confirmMock.mockResolvedValue(true)
    const flushGate=deferred<number>()
    invokeMock.mockResolvedValue({exitCode:0,stdout:'ok',stderr:'',durationMs:10})
    const flushMock=vi.fn().mockImplementationOnce(()=>flushGate.promise).mockResolvedValue(5)
    const {result,onNotice}=await mountRuns(flushMock)

    act(()=>{
      void result.current.start({...item,nativeId:'btn-1'})
      void result.current.start({...item,nativeId:'btn-1'})
    })
    expect(confirmMock).toHaveBeenCalledTimes(1)
    expect(result.current.runs).toEqual({}) // запуск ещё ждёт подтверждённой записи

    await act(async()=>{flushGate.reject(new Error('не записалось'));await Promise.resolve()})
    expect(invokeMock.mock.calls.filter(c=>c[0]==='run_button')).toHaveLength(0)
    expect(onNotice).toHaveBeenCalledWith('Изменения не сохранены — запуск отменён. Повторите сохранение.')

    // Повторное действие после ошибки уже допускается (слот освобождён).
    confirmMock.mockResolvedValueOnce(true)
    invokeMock.mockResolvedValueOnce({exitCode:0,stdout:'ok',stderr:'',durationMs:10,executedCommand:'cmd'})
    await act(async()=>{await result.current.start({...item,nativeId:'btn-1',ask:false});await Promise.resolve()})
    expect(invokeMock.mock.calls.filter(c=>c[0]==='run_button')).toHaveLength(1)
  })
})
