# LLM & AI Agent Compact Reference (`llms.txt`)

> Machine-optimized specification for minimal token consumption. For human tutorials and prose explanations, see [Introduction](../introduction.md). Standalone raw text file: [`llms.txt`](../../llms.txt) (also published at `/llms.txt`).

```text
# mofo@0.6.0 | AI-SPEC (indent=4sp;NO tabs;comments=#)

## TYPES
T := str | int(i64) | float(f64) | bool(True|False) | type | list[T] | dict[K,V] | Option[T] | Result[T,E] | StructName | EnumName
K := str|int|bool; empty `[]`/`{}` require typed target; `None` matches Option[T]; `Ok(v)`/`Err(e)` match Result[T,E]; list/dict/struct=mut_ref; str=immut

## GRAMMAR
Decl    := id ":" T "=" Expr                      # :T MANDATORY on init
Assign  := (id | Expr"["Expr"]" | Expr"."id) ("="|"+="|"-="|"*="|"/="|"//="|"%="|"**=") Expr
Struct  := "struct" id ":" NL IND (id ":" T | "requires" BoolExpr | "def" id "(self" ("," id":"T)* ")" ["->" T] ":" Block)+ DED  # ctor Name(f1,...); inv on ctor/mut/method
Enum    := "enum" id ":" NL IND (id ["(" T ("," T)* ")"] NL)+ DED  # Enum.Var | Enum.Var(args)
Match   := "match" Expr ":" NL IND ("case" Pat ":" Block)+ DED     # static exhaustiveness; Pat := Enum.Var[(ids)]|Some(id)|None|Ok(id)|Err(id)|lit|_
If      := "if" Expr ":" NL Block ("elif" Expr ":" NL Block)* ("else:" NL Block)?
While   := "while" Expr ":" NL Block
ForRng  := "for" id "in" "rangef(" Expr ("," Expr ("," Expr)?)? "):" NL Block
ForEach := "for" id "in" (list[T]|dict[K,V]|str) ":" NL Block
LoopCtl := "break" | "continue" | "pass"
Fn      := "def" id "(" [id":"T ("," id":"T)*] ")" ["->" T] ":" NL Cnt* Stmt+
Cnt     := ("requires" | "ensures") BoolExpr      # top of def; `result`:ret_T in ensures iff ->T
Ret     := "return" Expr?                         # all paths in ->T fn must return
ModPath := id ("." id)*                                # resolves <ModPath>.mofo rel to importer
Import  := "import" ModPath ["as" id] | "from" ModPath "import" id["as"id]("," id["as"id])*  # top-level only
Stmt    := Import|Struct|Decl|Assign|If|While|ForRng|ForEach|LoopCtl|Fn|Ret|Expr
         | "printf(" Expr ")" | "appendf(" list[T] "," T ")" | "assertf(" BoolExpr ("," str)? ")"

## OPS & SEMANTICS
Arith   := + - * / // % ** u+ u-  # / -> float always; //,% = Py floor; int+float -> float; + concats str|list[T]
Cmp     := == != < <= > >= in "not in"  # Py-chained short-circuit -> bool; `in` works on str,list[T],dict[K,V]
Logic   := and or not                      # short-circuit value; falsy={False,0,0.0,"",[],{},None}
Narrow  := `if x!=None:` | `if x==None: exit` | `requires x!=None` -> Option[T]=>T; `if is_okf(r):` | `if is_errf(r): exit` | `requires is_okf(r)` -> proves Result[T,E] variant
Index   := target"["int"]"                 # i<0 -> len+i; literal-list oob rejected statically
Slice   := target"["[int]":"[int][":"[int]]"]" # new str|list[T]; step==0 rejected statically

## BUILTINS (*f suffix required, except Ok/Err)
inputf(p?:str)->str | typef(x)->type | intf(x?)->int | floatf(x?)->float
strf(x?)->str | boolf(x?)->bool | absf(n)->n | powf(b,e[,m])->num
minf(a,b,...|list[T])->T | maxf(a,b,...|list[T])->T | lenf(str|list[T]|dict[K,V])->int
popf(xs:list[T],i?:int)->T | splitf(s:str,sep?:str)->list[str] | joinf(sep:str,xs:list[str])->str | trimf(s:str)->str
formatf(tmpl:str,...)->str | replacef(s:str,old:str,new:str)->str | upperf(s:str)->str | lowerf(s:str)->str
keysf(d:dict[K,V])->list[K] | valuesf(d:dict[K,V])->list[V] | getf(d:dict[K,V],k:K)->Option[V] | unwrapf(o:Option[T],d?:T)->T
Ok(v)->Result[T,E] | Err(e)->Result[T,E] | is_okf(r)->bool | is_errf(r)->bool | unwrap_okf(r,d?:T)->T | unwrap_errf(r)->E
argsf()->list[str] | envf(name:str)->Option[str] | existsf(path:str)->bool | readf(path:str)->str | try_readf(path:str)->Result[str,str] | try_intf(s:str)->Result[int,str]
# Statements (not exprs): printf(x), appendf(xs,v), sortf(xs), writef(path:str,content:str), assertf(cond[,msg])
# String escapes: \n \r \t \" \\ (others -> InvalidEscape)

## BANNED PYTHONISMS (WILL FAIL)
x=1(no type), print/input/type/int/float/str/bool/abs/pow/min/max/len/range/split/join/strip/pop/sort/keys/values,
xs.append(), bare `assert x`, class, set/tuple,
comprehensions, lambda, f"...", try/except, default params, \t indentation

## CLI & JSON VERIFICATION
mofo --json check <file.mofo>         # lex+parse+typecheck+static_contracts (exit 0|1)
mofo --json test [path=.]             # runs 0-arg void `def test_*():` isolated (sandboxed fs/env); skips non-test exec
mofo --json <file.mofo> [args...]     # runs + captures printf lines in `output`; forwards args to argsf()
JSON_OK  := {"ok":true,"command":"check|run|test","output"?:[],"summary"?:{total,passed,failed}}
JSON_ERR := {"ok":false,"command":...,"file":...,"stage":"lex|parse|typecheck|runtime|test|io|cli","error_type":...,"line":n|null,"column":n|null,"message":...}
STATIC_ERRS := non-bool contract | const-False requires/ensures | rangef(_,_,0) | [lit][const_oob]
RUNTIME_ERRS := PreconditionError|PostconditionError|AssertionError|ZeroDivisionError|IndexError|KeyError|ValueError|OverflowError|RecursionError(depth>64)|IoError

## MIN_EXAMPLE
def clamp(v:int,lo:int,hi:int)->int:
    requires lo<=hi
    ensures lo<=result<=hi
    if v<lo:
        return lo
    elif v>hi:
        return hi
    return v
def test_clamp():
    assertf(clamp(15,0,10)==10)
```
