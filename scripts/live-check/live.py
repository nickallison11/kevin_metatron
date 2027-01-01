import json,hmac,hashlib,base64,time,urllib.request,urllib.error,subprocess,uuid,concurrent.futures as cf,sys
B="http://127.0.0.1:4199"; SEC=b"check-only-jwt-secret"; DB="metatron_check_0101"
def sql(q):
    r=subprocess.run(["sudo","-u","postgres","psql","-At","-v","ON_ERROR_STOP=1",DB,"-c",q],capture_output=True,text=True,cwd="/tmp")
    if r.returncode: print("SQL",r.stderr[:300]); 
    return r.stdout.strip()
b=lambda x:base64.urlsafe_b64encode(x).rstrip(b"=").decode()
def jwt(c):
    h=b(b'{"alg":"HS256","typ":"JWT"}')+"."+b(json.dumps(c).encode()); return h+"."+b(hmac.new(SEC,h.encode(),hashlib.sha256).digest())
def call(m,p,t=None,d=None,raw=None,h={}):
    data=raw if raw is not None else (json.dumps(d).encode() if d is not None else None)
    r=urllib.request.Request(B+p,data=data,method=m,headers={"Content-Type":"application/json",**({"Authorization":"Bearer "+t} if t else {}),**h})
    try:
        with urllib.request.urlopen(r,timeout=30) as x: s,o=x.status,x.read()
    except urllib.error.HTTPError as e: s,o=e.code,e.read()
    o=o.decode(errors="replace")
    try: return s,json.loads(o)
    except Exception: return s,o
ok=bad=0
def t(name,cond,info=""):
    global ok,bad
    if cond: ok+=1; print("ok  ",name)
    else: bad+=1; print("FAIL",name,str(info)[:300])
U={}
def user(k,role,extra=""):
    i=str(uuid.uuid4()); U[k]=i
    sql(f"INSERT INTO users(id,email,role,password_hash{',' if extra else ''}{extra.split('=')[0] if extra else ''}) VALUES ('{i}','{k}@x.test','{role}','x'{',' if extra else ''}{extra.split('=')[1] if extra else ''})")
    return jwt({"sub":i,"role":role,"exp":4102444800})
F=user("founder","STARTUP"); F2=user("founder2","STARTUP","is_suspended=true"); I=user("investor","INVESTOR"); C=user("conn","INTERMEDIARY")
part=jwt({"sub":U["founder"],"role":"STARTUP","exp":4102444800,"two_fa_pending":True})
t("1 partial 2FA token refused",call("GET","/auth/me",part)[0]==401)
t("1 normal token works",call("GET","/auth/me",F)[0]==200,call("GET","/auth/me",F))
t("3 suspended refused on pitches, pools",call("GET","/pitches",F2)[0] in(401,403) and call("GET","/pools",F2)[0] in(401,403))
t("3 partial refused on pitches",call("GET","/pitches",part)[0]==401)
t("3 founder reads pitches",call("GET","/pitches",F)[0]==200,call("GET","/pitches",F))
p=lambda n,**k:{"company_name":n,"one_liner":"x","stage":"seed","sector":"FinTech","country":"DE","website":"acme.com",**k}
r=call("PUT","/profile",F,p("QA Ledger",pitch_deck_url="javascript:alert(1)")); t("18 javascript: deck link dropped",r[0]==200 and not r[1].get("pitch_deck_url"),r)
t("website kept",r[1].get("website")=="https://acme.com",r)
sql(f"INSERT INTO profiles(user_id,company_name,sector,country,is_publicly_listed) VALUES('{U['founder2']}','Suspended Co','FinTech','DE',true); UPDATE profiles SET is_publicly_listed=true")
r=call("GET","/ratings/startups"); t("4 public list hides suspended",r[0]==200 and "QA Ledger" in str(r[1]) and "Suspended" not in str(r[1]),r)
t("4 public page hides suspended",call("GET","/ratings/startups/"+U["founder2"])[0]==404 and call("GET","/ratings/startups/"+U["founder"])[0]==200)
t("18 investor: min above max",call("PUT","/investor-profile",I,{"firm_name":"QA Cap","ticket_size_min":5,"ticket_size_max":1})[0]==400)
t("18 investor: negative",call("PUT","/investor-profile",I,{"firm_name":"QA Cap","ticket_size_min":-5})[0]==400)
r=call("PUT","/investor-profile",I,{"firm_name":"QA Cap","ticket_size_min":1,"ticket_size_max":5,"sectors":["FinTech"],"country":"KE"}); t("investor saves",r[0]==200,r)
P={"title":"T","description":"d"}
t("18 pitch without title",call("POST","/pitches",F,{"title":" "})[0]==400)
t("18 2 MB pitch",call("POST","/pitches",F,{"title":"T","description":"x"*2000000})[0]==400)
t("18 negative team",call("POST","/pitches",F,{"title":"T","team_size":-4})[0]==400)
r=call("POST","/pitches",F,raw=b'{"title":"T","description":"a\\u0000b"}'); t("18 NUL character",r[0]==200 and r[1]["description"]=="ab",r)
r=call("PUT","/pitches/"+r[1]["id"],F,{"description":"new"}) if r[0]==200 else r; t("pitch update works",r[0]==200,r)
# contacts
n="/connector-profile/network"; c=lambda **k:{"role":"investor","name":"John Smith",**k}
r=call("POST",n,C,c(email="j@a.com",firm_or_company="A",website="javascript:alert(1)")); t("14 first contact, bad link dropped",r[0]==200 and not r[1].get("website"),r)
r=call("POST",n,C,c(email="j@b.com",firm_or_company="B")); t("14 namesake accepted",r[0]==200,r)
r=call("POST",n,C,c(email="j@a.com")); t("14 duplicate is 409",r[0]==409,r)
t("18 bad email",call("POST",n,C,c(name="Z",email="nope"))[0]==400)
lim=call("GET",n+"/limits",C)[1]; 
have=int(sql(f"select count(*) from connector_network_contacts where connector_user_id='{U['conn']}'")); L=lim.get("contact_limit") or lim.get("limit") or 0
sql(f"INSERT INTO connector_network_contacts(connector_user_id,role,name) SELECT '{U['conn']}','investor','Fill '||g FROM generate_series(1,{max(L-have-2,0)}) g")
r=call("POST",n+"/csv",C,{"csv":"role,name\n"+"\n".join(f"investor,New {i}" for i in range(5))}); t("14 CSV over the limit tells",r[0]==200 and r[1].get("imported")==2 and r[1].get("over_limit")==3,(r,lim))
# intros
def match(a,b_,ty="investor_founder"):
    i=str(uuid.uuid4()); sql(f"INSERT INTO kevin_matches(id,for_user_id,matched_user_id,match_type,score) VALUES('{i}','{a}','{b_}','{ty}',80)"); return i
m=match(U["investor"],U["founder"])
t("5 accept without request refused",call("POST",f"/kevin-matches/{m}/accept-intro",F)[0]==409)
with cf.ThreadPoolExecutor(6) as ex: rs=[x[0] for x in ex.map(lambda _:call("POST",f"/kevin-matches/{m}/request-intro",I),range(6))]
t("7 six clicks, one request",sorted(rs)==[200]+[409]*5,rs)
r=call("GET","/connections",F); t("6 no email before accepting",r[0]==200 and "investor@x.test" not in str(r[1]) and "QA Cap" in str(r[1]),r)
r=call("GET","/kevin-matches/received-intros",F); t("6 no email in received intros",r[0]==200 and "x.test" not in str(r[1]) and m in str(r[1]),r)
with cf.ThreadPoolExecutor(6) as ex: rs=[x[0] for x in ex.map(lambda _:call("POST",f"/kevin-matches/{m}/accept-intro",F),range(6))]
t("7 six accepts, one counts",sorted(rs)==[200]+[409]*5,rs)
r=call("GET","/connections",F); t("6 email after accepting",r[0]==200 and "investor@x.test" in str(r[1]),r)
F3=user("founder3","STARTUP"); m2=match(U["founder3"],U["investor"],"founder_investor")
r=call("POST",f"/kevin-matches/{m2}/request-intro",F3); t("founder path request",r[0] in(200,400,409),r); print("    ",r, sql(f"select intro_requested_at is not null from kevin_matches where id='{m2}'"))
# messages
r=call("POST","/messages/direct",F,{"recipient_id":U["investor"],"body":"hello there"}); t("13 message sent",r[0]==200,r)
time.sleep(.5); s=sql(f"select content from kevin_chat_turns where user_id='{U['investor']}' and content like '%New message%'"); t("13 alert names company, no email, no text","QA Ledger" in s and "x.test" not in s and "hello" not in s,s)
r=call("GET","/messages/conversations",F); t("17 conversation name","QA Cap" in str(r[1]) and "x.test" not in str(r[1]),r)
# stripe
def hook(ty,obj):
    b_=json.dumps({"id":"evt_"+uuid.uuid4().hex,"type":ty,"data":{"object":obj}}).encode(); ts=str(int(time.time()))
    return call("POST","/commerce/stripe/webhook",raw=b_,h={"Stripe-Signature":f"t={ts},v1="+hmac.new(b"whsec_check",ts.encode()+b"."+b_,hashlib.sha256).hexdigest()})
now=int(time.time())
def s_(i,st,key,d): return {"id":i,"object":"subscription","status":st,"customer":"cus_q","metadata":{"user_id":U["founder3"]},"cancel_at_period_end":False,"items":{"data":[{"current_period_end":now+d*86400,"current_period_start":now,"price":{"lookup_key":key}}]}}
st=lambda:sql(f"select stripe_subscription_id,subscription_plan,is_basic,is_pro from users where id='{U['founder3']}'")
print("    webhook",hook("customer.subscription.updated",s_("sub_old","active","basic_monthly_eur",20)),st())
hook("customer.subscription.created",s_("sub_new","active","pro_monthly_eur",30)); t("2 newer Pro takes over",st()=="sub_new|pro|f|t",st())
hook("customer.subscription.updated",s_("sub_old","active","basic_monthly_eur",50)); t("2 old Basic event ignored",st()=="sub_new|pro|f|t",st())
hook("customer.subscription.deleted",s_("sub_old","canceled","basic_monthly_eur",20)); t("2 old one ending keeps Pro",st()=="sub_new|pro|f|t",st())
# Kevin's tools, through the AI connection (no AI involved)
sql("INSERT INTO mcp_clients VALUES('q','q','{}')")
TK={}
def tool(k,name,**a):
    if k not in TK:
        TK[k]="tok"+k; sql(f"INSERT INTO mcp_tokens(token_hash,kind,client_id,user_id,expires_at) VALUES('{hashlib.sha256(TK[k].encode()).hexdigest()}','access','q','{U[k]}',now()+interval '1 hour')")
    r=call("POST","/mcp",TK[k],{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":a}},h={"Accept":"application/json, text/event-stream"})
    try: return r[1]["result"]["content"][0]["text"]
    except Exception: return str(r)
x=tool("investor","search_network",query="fintech startups in Germany"); t("10 sector + country finds the member","QA Ledger" in x and "Suspended" not in x,x)
x=tool("investor","search_network",query="fintech in France"); t("10 other country doesn't","QA Ledger" not in x,x)
x=tool("founder3","search_network",query="fintech investors in East Africa"); t("10 region finds the investor","QA Cap" in x,x)
own=sql(f"select id from connector_network_contacts where name='Fill 1'"); sql(f"INSERT INTO kevin_matches(id,for_user_id,contact_id,match_type,score,display_name,display_sector,display_country) VALUES(gen_random_uuid(),'{U['founder3']}','{own}','founder_investor',90,'SemperVirensVC','HealthTech','US')")
x=tool("founder3","search_network",query="SemperVirens"); t("10 own match outside metatron found","SemperVirensVC" in x,x)
x=tool("founder3","hide_match",match="SemperVirensVC"); t("8 hide",x.startswith("Done"),x)
x=tool("founder3","search_network",query="SemperVirens"); t("8 hidden is gone","SemperVirensVC (" not in x,x)
x=tool("founder3","hide_match",match="sempervirensvc",show_again=True); t("8 undo",x.startswith("Done"),x)
x=tool("founder3","search_network",query="SemperVirens"); t("8 it's back","SemperVirensVC (" in x,x)
x=tool("conn","update_connector_profile",organisation="QA Hub",country="Kenya"); t("8 connector organisation saved",x.startswith("Saved") and sql(f"select organisation||country from connector_profiles where user_id='{U['conn']}'")=="QA HubKE",x)
x=tool("conn","get_my_overview"); t("8 Kevin sees it","Organisation: QA Hub" in x,x)
x=tool("investor","update_investor_profile",ticket_size_min=900); t("18 Kevin: min above saved max refused",x.startswith("Not saved"),x)
x=tool("investor","get_my_overview"); t("overview loads","Role: Investor" in x,x)
# founder asks an investor for an intro
sql(f"INSERT INTO profiles(user_id,company_name,one_liner,sector,stage,country) VALUES('{U['founder3']}','QA Three','x','FinTech','seed','DE')")
call("POST","/pitches",F3,{"title":"QA Three","description":"We do x."})
sql(f"update users set whatsapp_number='10000000000' where id='{U['investor']}'")
with cf.ThreadPoolExecutor(4) as ex: rs=[z for z in ex.map(lambda _:call("POST",f"/kevin-matches/{m2}/request-intro",F3),range(4))]
t("7 founder path: four clicks, one request",sorted(z[0] for z in rs)==[200,409,409,409],rs)
time.sleep(1); s=sql(f"select content from kevin_chat_turns where user_id='{U['investor']}' and content ilike '%QA Three%'"); t("6 founder's email not in the request",s!="" and "x.test" not in s,s)
# unsubscribe, reset
d=f"{U['founder']}:weekly"; tok=d+":"+hmac.new(b"check-unsub",d.encode(),hashlib.sha256).hexdigest(); un=lambda:sql(f"select count(*) from email_preferences where user_id='{U['founder']}' and unsubscribed_all")
r=call("GET","/unsubscribe?token="+tok); t("21 opening the link changes nothing",r[0]==200 and "<button" in r[1] and un()=="0",r)
call("POST","/unsubscribe?token="+tok); t("21 the button does",un()=="1")
hs=[hashlib.sha256(x).hexdigest() for x in(b"tokA",b"tokB")]
for x in hs: sql(f"insert into password_reset_tokens(user_id,token_hash,expires_at) values('{U['founder2']}','{x}',now()+interval '1 hour')")
r=call("POST","/auth/reset-password",d={"token":"tokA","new_password":"blue horse battery","password":"blue horse battery"}); r2=call("POST","/auth/reset-password",d={"token":"tokB","new_password":"green horse battery","password":"green horse battery"}); t("21 second reset link dead",r[0] in(200,204) and r2[0] in(400,401),(r,r2))
# decks: the text goes with the deck
F4=user("founder4","STARTUP"); sql(f"INSERT INTO profiles(user_id,company_name,pitch_deck_url,deck_text,deck_read_at,deck_uploaded_at) VALUES('{U['founder4']}','QA Deck','http://localhost:3000/deck/{'0'*32}','OLD DECK TEXT',now(),now())")
dk=lambda:sql(f"select coalesce(deck_text,'-'),deck_read_at is null,pitch_deck_url is not null from profiles where user_id='{U['founder4']}'")
pdf=b'--qq\r\nContent-Disposition: form-data; name="file"; filename="new.pdf"\r\nContent-Type: application/pdf\r\n\r\n%PDF-1.4\n1 0 obj<</Type/Catalog>>endobj\ntrailer<</Root 1 0 R>>\n%%EOF\r\n--qq--\r\n'
r=call("POST","/uploads/pitch-deck",F4,raw=pdf,h={"Content-Type":"multipart/form-data; boundary=qq"}); t("25 new deck drops the old text",r[0]==201 and dk()=="-|t|t",(r,dk()))
sql(f"update profiles set deck_text='NEW DECK TEXT',deck_read_at=now() where user_id='{U['founder4']}'")
r=call("DELETE","/uploads/pitch-deck",F4); t("26 deleting the deck deletes its text",r[0]==204 and dk()=="-|t|f",(r,dk()))
# all four criteria before matching; counts follow profile changes
F5=user("founder5","STARTUP"); I2=user("investor2","INVESTOR")
sql(f"INSERT INTO profiles(user_id,company_name,one_liner,sector,stage,country) VALUES('{U['founder5']}','QA Naija','x','FinTech','seed','NG'); INSERT INTO investor_profiles(user_id,firm_name,sectors,stages,ticket_size_min,ticket_size_max) VALUES('{U['investor2']}','QA Region','{{FinTech}}','{{seed}}',100000,500000)")
nx=lambda tk:(call("GET","/next-step",tk)[1] or {}); gen=lambda tk:call("POST","/kevin-matches",tk)
r=nx(I2); t("27 investor asked where they invest",r.get("title")=="Add where you invest" and "Kevin needs this" in str(r.get("detail")),r)
t("27 no matching while incomplete",gen(I2)[0]==200 and gen(F5)[0]==200,(gen(I2),gen(F5)))
x=tool("investor2","get_my_overview"); t("27 Kevin knows what to ask","New matches are on hold" in x and "regions they invest in" in x,x)
crit=json.dumps([{"key":"sector","state":"yes","investor":"FinTech","startup":"FinTech"},{"key":"stage","state":"yes","investor":"Seed","startup":"Seed"},{"key":"cheque","state":"unknown","investor":"Cheques $100K–$500K","startup":"Raise not given"}])
m5=match(U["founder5"],U["investor2"],"founder_investor"); sql(f"UPDATE kevin_matches SET criteria='{crit}',generated_at=now()-interval '1 hour',weekly_email_sent_at=date_trunc('month',now())-interval '3 days',first_matched_at=date_trunc('month',now())-interval '3 days' WHERE id='{m5}'; UPDATE profiles SET updated_at=now()-interval '2 hours' WHERE user_id='{U['founder5']}'; UPDATE investor_profiles SET updated_at=now()-interval '2 hours' WHERE user_id='{U['investor2']}'")
line=lambda:(call("GET",f"/api/founders/{U['founder5']}/monthly-summary",h={"x-cron-secret":"check"})[1].get("matches") or [{}])[0].get("criteria")
t("27 email says what is missing",line()=="You meet 2 of their 3 criteria · Add your raise to compare it",line())
x=tool("investor2","update_investor_profile",geographies=["Africa"]); t("27 Kevin saves the regions",x.startswith("Saved") and sql(f"select geographies from investor_profiles where user_id='{U['investor2']}'")=="{Africa}",x)
x=tool("investor2","update_investor_profile",geographies=["Europe","Kenya","africa"]); g=sql(f"select geographies from investor_profiles where user_id='{U['investor2']}'"); t("31 more regions are added, none lost",g=="{Africa,Europe,Kenya}",(x,g))
x=tool("investor2","update_investor_profile",remove_geographies=["europe"]); g=sql(f"select geographies from investor_profiles where user_id='{U['investor2']}'"); t("31 one region removed",g=="{Africa,Kenya}",(x,g))
x=tool("investor2","get_my_overview"); t("31 Kevin sees the regions",'["Africa", "Kenya"]' in x,x)
g3=lambda:sql(f"select countries::text||country from investor_profiles where user_id='{U['investor']}'")
B0={"firm_name":"QA Cap","ticket_size_min":1,"ticket_size_max":5,"sectors":["FinTech"]}
r=call("PUT","/investor-profile",I,{**B0,"country":"KE","countries":["KE","GB"]}); t("33 two bases saved",r[1].get("countries")==["KE","GB"] and g3()=="{KE,GB}KE",(r,g3()))
call("PUT","/investor-profile",I,{**B0,"country":"DE"}); t("33 older app changes the main one only",g3()=="{DE,GB}DE",g3())
x=tool("investor","update_investor_profile",countries=["Austria"],remove_countries=["Germany"]); t("33 Kevin adds and removes a base",x.startswith("Saved") and g3()=="{GB,AT}GB",(x,g3()))
x=tool("investor","update_investor_profile",countries=["Narnia"]); t("33 unknown country refused",x.startswith("Not saved") and g3()=="{GB,AT}GB",x)
r=call("GET",f"/investor-profile/public/{U['investor']}",F5); t("33 founders see both",r[1]["profile"]["countries"]==["GB","AT"],r)
r=call("GET","/investor-profile/all",F5); t("33 Browse lists both",any(i["countries"]==["GB","AT"] for i in r[1]),r)
x=tool("founder3","search_network",query="fintech investors in Austria"); t("33 found by the second base","QA Cap" in x and "United Kingdom, Austria" in x,x)
x=tool("investor","get_my_overview"); t("33 Kevin sees both","based in=United Kingdom, Austria" in x,x)
call("PUT","/investor-profile",I,{**B0,"country":"KE","countries":["KE"]})
t("27 new region counted in the email",line()=="You meet 3 of their 4 criteria · Add your raise to compare it",line())
r=call("POST","/pitches",F5,{"title":"QA Naija","funding_ask":"$400K seed"}); t("27 raise counted on the card",r[0]==200 and call("GET","/kevin-matches",F5)[1][0]["criteria"]["short"]=="4 of 4",(r,call("GET","/kevin-matches",F5)))
sql(f"DELETE FROM kevin_matches WHERE id='{m5}'")  # else the 7-day cache answers
t("27 complete: matching starts","GEMINI_API_KEY" in str(gen(I2)) and "GEMINI_API_KEY" in str(gen(F5)),(gen(I2),gen(F5)))
# export, delete
r=call("GET","/auth/me/export",I); t("20 export complete",r[0]==200 and all(k in r[1] for k in("kevin_chats","matches","network_contacts","investor_profile","invoices","account")) and len(r[1]["matches"])==1,r)
sql(f"insert into subscription_invoices(user_id,amount,currency,payment_method,tier,period_start,period_end) values('{U['founder']}',1,'eur','stripe','annual',now(),now()); insert into llm_usage(user_id,feature,provider,model,cost_usd) values('{U['founder']}','t','t','t',1)")
r=call("DELETE","/auth/account",F); t("16 delete account",r[0]==204,r)
t("16 invoice and spend kept, messages gone",sql("select (select deleted_account_email from subscription_invoices),(select count(*) from llm_usage),(select count(*) from messages)")=="founder@x.test|1|0",sql("select (select deleted_account_email from subscription_invoices),(select count(*) from llm_usage),(select count(*) from messages)"))
print(ok,"ok",bad,"failed")
