export type Offer = {
  repo:string,revision:string,title:string,quant:string,parts:{name:string,bytes:number,sha256:string}[],
  license:string,commercial:string,publisherKind:string,updated:string|null,downloads:number|null,
  architecture:string,support:string,blocked:string|null,description:string,layers:number|null,moe:boolean,lazyBytes:number,
  key:string,sizeBytes:number,installed:string|null,destination:string
}
export type Task = {
  key:string,title:string,quant:string,state:string,received:number,total:number,speed:number,error:string|null,installed:string|null,
  retainedBytes:number,cleanupError:string|null,cleaning:boolean
}
export type TaskAction = 'pause' | 'resume' | 'cancel' | 'discard' | 'clear' | 'retry'
export type Results={offers:Offer[],warning:string|null}
