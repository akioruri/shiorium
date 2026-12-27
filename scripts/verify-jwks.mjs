// Local signature compatibility check. All private keys stay in this process.
import { generateKeyPairSync, sign } from 'node:crypto';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdtemp, writeFile, unlink, rmdir } from 'node:fs/promises';
import { request } from 'node:http';
import { createServer } from 'node:net';
import assert from 'node:assert/strict';
import { setTimeout as delay } from 'node:timers/promises';

const dir = await mkdtemp('target/test-jwks-');
const path = dir + '/public.json';
const host = '127.0.0.1';
const reservation = createServer().listen(0, host);
await once(reservation,'listening');
const {port} = reservation.address();
reservation.close();
await once(reservation,'close');

const issuer = 'https://issuer.example.invalid/oidc';
const origin = 'https://probe.example.invalid';
const b64 = data => Buffer.from(JSON.stringify(data)).toString('base64url');
const call = token => new Promise((resolve,reject) => {
    const req = request({host,port,path:'/mcp',method:'POST',headers:{
        host:new URL(origin).host, authorization:'Bearer '+token,
        'content-type':'application/json', accept:'application/json, text/event-stream'
    }}, res => {
        let body='';
        res.on('data',part=>{body+=part});
        res.on('end',()=>resolve([res.statusCode,body]));
    });
    req.on('error',reject);
    req.end(JSON.stringify({jsonrpc:'2.0',id:1,method:'tools/call',params:{name:'whoami',arguments:{}}}));
});
const child = spawn('target/debug/shiorium',['probe'],{env:{
    SHIORIUM_MODE:'jwks',SHIORIUM_JWKS_FILE:path,SHIORIUM_POLICY:'fixtures/access.json',
    SHIORIUM_ISSUER:issuer,SHIORIUM_ORIGIN:origin,SHIORIUM_BIND:host+':'+port
},stdio:['ignore','ignore','inherit']});
try {
    for(let i=0;i<100;i++){
        if(child.exitCode!==null)throw Error('probe stopped');
        if(await fetch('http://'+host+':'+port+'/healthz').then(r=>r.ok).catch(()=>false))break;
        await delay(30);
    }
    let previous;
    for(const [alg,curve] of [['RS256',null],['ES256','prime256v1'],['ES384','secp384r1']]){
        const {publicKey,privateKey}=curve?generateKeyPairSync('ec',{namedCurve:curve}):generateKeyPairSync('rsa',{modulusLength:2048});
        const kid='test-'+alg;
        const key={...publicKey.export({format:'jwk'}),alg,kid,use:'sig'};
        await writeFile(path, JSON.stringify({keys:[key]}));
        const message=b64({typ:'at+jwt',alg,kid})+'.'+b64({iss:issuer,sub:'alice',scope:'knowledge:read',aud:origin+'/mcp',exp:Math.floor(Date.now()/1000)+60});
        const signature=sign(alg==='ES384'?'sha384':'sha256',Buffer.from(message),{key:privateKey,dsaEncoding:'ieee-p1363'});
        const token=message+'.'+signature.toString('base64url');
        const [status,body]=await call(token);
        assert.equal(status,200,alg);
        assert.equal(JSON.parse(body).result.structuredContent.sub,'alice');
        if(previous)assert.equal((await call(previous))[0],401);
        await writeFile(path,JSON.stringify({keys:[{...key,use:'enc'}]}));
        assert.equal((await call(token))[0],401);
        previous=token;
        console.log(alg,'OK');
    }
}finally{
    if(child.exitCode===null){child.kill('SIGINT');await once(child,'exit');}
    await unlink(path).catch(()=>{});
    await rmdir(dir);
}
