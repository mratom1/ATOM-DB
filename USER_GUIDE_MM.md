# ATOM DB developer preview (မြန်မာ)
ATOM DB ဟာ အခြား database engine တစ်ခုကို အခြေခံထားတာမဟုတ်တဲ့ Rust storage engine ဖြစ်ပါတယ်။ လောလောဆယ် SQL နဲ့ UI မပါသေးတဲ့ ပထမအဆင့်ဖြစ်ပါတယ်။ Rust 1.90 နှင့်အထက်ရှိရင် `cargo build --release --offline` နဲ့ build လုပ်ပြီး `atomdb help` ကို ကြည့်နိုင်သည်။

`create demo.atomdb` ဖြင့် database အသစ်ဖွင့်၊ `put demo.atomdb 42 "မင်္ဂလာပါ"` ဖြင့် record သိမ်း၊ `get demo.atomdb 42` ဖြင့် ဖတ်၊ `scan demo.atomdb 0 100 20` ဖြင့် အများဆုံး ၂၀ ခု ဖတ်၊ `check demo.atomdb` ဖြင့် integrity စစ်နိုင်သည်။ ဖတ်ထားသော value ကို hex ဖြင့်ပြသည်။ Windows တွင် ကိုယ်တိုင် build လုပ်ပြီး exe သုံးနိုင်သော်လည်း လက်တွေ့ Windows test မပြီးသေးပါ။

အရေးကြီး data နှင့် production သုံးရန် မပြင်ဆင်ပြီးသေးပါ။ Encryption, SQL, server, Studio နှင့် SDK များကို နောက်အဆင့်များ၌ တည်ဆောက်မည်။

`export demo.atomdb demo.atomrows` ဖြင့် record များကို အစဉ်လိုက် stream အဖြစ်ထုတ်နိုင်ပြီး `import compacted.atomdb demo.atomrows` ဖြင့် database အသစ်ထဲသို့ ပြန်ထည့်နိုင်သည်။ မူရင်းကို မဖျက်၊ မပြောင်းပါ။ ဤ export ဖိုင်သည် plaintext ဖြစ်သည်။

0.2.0 မှာ read cache၊ transaction အတွင်း buffering နှင့် နဂို v1 format ပြန်ဖတ်နိုင်မှု ပါဝင်သည်။ 100 million synthetic record များကို အစမှအဆုံး key/value တစ်ခုချင်းစီ ပြန်စစ်ရာ အောင်မြင်သည်။ Production database အဖြစ် အသုံးမပြုသေးရန်။

0.3.0: `atomdb compact old.atomdb new.atomdb` ကို သုံးပြီး ဖျက်ထားသော records နှင့်မလိုတော့သော pages မပါသည့် database အသစ် ဖန်တီးနိုင်သည်။ မူရင်းဖိုင်ကို မပြောင်းပါ။ Record တစ်ခုချင်းစီကို တိုက်စစ်ပြီးမှ destination ကို ထုတ်ပေးသည်။ ရှိပြီးသားဖိုင်ကို အစားမထိုးပါ။
