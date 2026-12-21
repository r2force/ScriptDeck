import {describe,expect,it} from 'vitest'
import {CRON_TEMPLATE,checkCron} from './cron'

describe('cron validation',()=>{
  it('accepts the template and common expressions',()=>{
    for(const expression of [CRON_TEMPLATE,'* * * * *','*/30 * * * *','0 9 * * 1-5','15 2 1,15 * *','0 0 * jan mon']){
      expect(checkCron(expression),expression).toMatchObject({ok:true})
    }
  })

  it('tolerates extra spaces around fields',()=>{
    expect(checkCron('  0   20  *  *  *  ').ok).toBe(true)
  })

  it('rejects a wrong field count',()=>{
    expect(checkCron('').ok).toBe(false)
    expect(checkCron('0 20 * *').ok).toBe(false)
    expect(checkCron('0 20 * * * *').ok).toBe(false)
  })

  it('rejects out-of-range values and malformed fields',()=>{
    for(const expression of ['60 * * * *','* 24 * * *','0 0 0 * *','0 0 * 13 *','0 0 * * 8','*/0 * * * *','5-1 * * * *','1,,2 * * * *','* * * *'/* wrong count */]){
      expect(checkCron(expression),expression).toMatchObject({ok:false})
    }
  })

  it('reports the failing field in russian',()=>{
    expect(checkCron('0 99 * * *').message).toContain('час')
    expect(checkCron('0 20 * * *').message).toContain('корректно')
  })
})
