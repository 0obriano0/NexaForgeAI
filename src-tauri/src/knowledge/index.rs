use super::{sql, Result, Source};
use rusqlite::{Connection, Transaction, params};
use std::collections::BTreeMap;

const EXCERPT: usize = 780;
const TOTAL: usize = 1600;
const MAX_QUERY_TERMS: usize = 64;

fn is_han(c: char) -> bool {
    matches!(c,'\u{3400}'..='\u{9fff}'|'\u{f900}'..='\u{faff}'|'\u{20000}'..='\u{323af}')
}

fn stop(term: &str) -> bool {
    matches!(term, "a"|"an"|"and"|"are"|"as"|"be"|"by"|"can"|"do"|"does"|"for"|"from"|"how"|"in"
        |"is"|"it"|"me"|"of"|"on"|"or"|"please"|"that"|"the"|"this"|"to"|"was"|"were"|"what"
        |"when"|"where"|"which"|"who"|"will"|"with"|"would"|"you"|"your"|"answer"|"about"|"tell"
        |"請問"|"可以"|"能否"|"是否"|"什麼"|"甚麼"|"如何"|"多少"|"哪些"|"哪裡"|"告訴"|"我們"|"你們"
        |"他們"|"這個"|"那個"|"這是"|"也是"|"一個"|"一些"|"以及"|"而且"|"如果"|"根據"|"內容"
        |"文件"|"資料"|"答案"|"回答"|"問題"|"資訊"|"請給"|"請用"|"找出"|"說明"|"的是"|"有關")
}

fn tokens(text:&str)->BTreeMap<String,u32> {
    let lower=text.to_lowercase();
    let mut counts=BTreeMap::new();
    let mut add=|term:&str| {
        if !stop(term) && term.chars().take(65).count()<=64 {
            *counts.entry(term.to_owned()).or_insert(0)+=1;
        }
    };
    // Index contiguous CJK bigrams, and complete non-CJK alphanumeric words.
    let mut latin=None;
    let mut han=None;
    for (i,c) in lower.char_indices() {
        if is_han(c) {
            if let Some(start)=latin.take() {add(&lower[start..i]);}
            if let Some(prev)=han {add(&lower[prev..i+c.len_utf8()]);}
            han=Some(i);
        } else {
            han=None;
            if c.is_alphanumeric() {latin.get_or_insert(i);}
            else if let Some(start)=latin.take() {add(&lower[start..i]);}
        }
    }
    if let Some(start)=latin {add(&lower[start..]);}
    counts
}

fn excerpts(text:&str)->Vec<(usize,&str)> {
    let mut result=Vec::new();
    let (mut start,mut line,mut start_line,mut length)=(0,1,1,0);
    for (offset,c) in text.char_indices() {
        if length==EXCERPT {
            result.push((start_line,&text[start..offset]));
            start=offset; start_line=line; length=0;
        }
        if c=='\n' {
            line+=1;
            // Prefer line boundaries once the excerpt can hold useful context.
            if length>=EXCERPT/2 {
                let end=offset+1;
                result.push((start_line,&text[start..end]));
                start=end; start_line=line; length=0;
                continue;
            }
        }
        length+=1;
    }
    if start<text.len() {result.push((start_line,&text[start..]));}
    result
}

pub(super) fn store(tx:&Transaction,document:i64,text:&str)->Result<()> {
    let mut insert=tx.prepare_cached("INSERT INTO excerpts(document_id,line,text) VALUES (?1,?2,?3)").map_err(sql)?;
    let mut term=tx.prepare_cached("INSERT INTO terms(excerpt_id,term,count) VALUES (?1,?2,?3)").map_err(sql)?;
    for (line,text) in excerpts(text) {
        let terms=tokens(text);
        if terms.is_empty() {continue;}
        insert.execute(params![document,line,text]).map_err(sql)?;
        let id=tx.last_insert_rowid();
        for (word,count) in terms {term.execute(params![id,word,count]).map_err(sql)?;}
    }
    Ok(())
}

pub(super) fn retrieve(conn:&Connection,base:i64,query:&str)->Result<Vec<Source>> {
    let text:String=query.chars().take(2048).collect();
    let words:Vec<_>=tokens(&text).into_keys()
        .filter(|word| word.chars().any(is_han) || word.chars().count()>=2)
        .take(MAX_QUERY_TERMS).map(|word|{
            let len=word.chars().count();
            let strong=if len>=3 && word.bytes().any(|b|b.is_ascii_digit()) {2}
                else if len>=6 && !word.chars().any(is_han) {1} else {0};
            (word,strong)
        }).collect();
    if words.is_empty(){return Ok(vec![]);}
    let q=serde_json::to_string(&words).map_err(|_|"無法處理搜尋詞。")?;
    let mut stmt=conn.prepare("
        WITH query(term,strong) AS (SELECT json_extract(value,'$[0]'),json_extract(value,'$[1]') FROM json_each(?1)),
        relevance AS (
          SELECT t.excerpt_id, count(*) AS coverage, sum(min(t.count,3)) AS freq, sum(q.strong) AS strong
          FROM query q JOIN terms t ON t.term=q.term
          JOIN excerpts e ON e.id=t.excerpt_id JOIN documents d ON d.id=e.document_id
          JOIN grants g ON g.id=d.grant_id AND g.base=?2 GROUP BY t.excerpt_id
        )
        SELECT d.rel,e.line,e.text FROM relevance r JOIN excerpts e ON e.id=r.excerpt_id
        JOIN documents d ON d.id=e.document_id
        WHERE (r.coverage>=2 AND (r.coverage*5>=?3 OR r.strong>=1))
           OR (r.coverage=1 AND (r.strong>=2 OR ?3=1 OR (r.strong=1 AND ?3<=3)))
        ORDER BY r.coverage DESC,r.strong DESC,r.freq DESC,e.id LIMIT 3
        ").map_err(sql)?;
    let rows=stmt.query_map(params![q,base,words.len()],|r|Ok(Source{path:r.get(0)?,line:r.get(1)?,text:r.get(2)?})).map_err(sql)?;
    let mut total=TOTAL;
    let mut results=Vec::new();
    for row in rows {
        let mut entry=row.map_err(sql)?;
        if total==0 {break;}
        if let Some((offset,_))=entry.text.char_indices().nth(total) { entry.text.truncate(offset); }
        total-=entry.text.chars().count();
        results.push(entry);
    }
    Ok(results)
}
