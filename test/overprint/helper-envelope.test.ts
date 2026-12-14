import {test,expect} from 'bun:test';
import {validateBackgroundInput} from '../../tools/browser/src/overprint';
const envelope={protocol:1,origin:'http://127.0.0.1:40468',thread:'test-thread',tool:'overprint_inspect',args:{}};
test('host helper transports future packaged tools without another compiled allowlist',()=>{
 expect(validateBackgroundInput({...envelope,tool:'overprint_future_command'}).tool).toBe('overprint_future_command');
 for(const patch of [{protocol:2},{tool:'files_write'},{tool:'overprint_../file'},{args:[]},{origin:'https://external.test'}])expect(()=>validateBackgroundInput({...envelope,...patch})).toThrow();
});
