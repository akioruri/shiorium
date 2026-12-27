# 数据库手册

## 物料字段定义

ITEM_CODE 字段表示物料编码。该字段是物料的唯一业务编号。

## 外部系统字段

ITEM_CODE_EXT 是外部系统的扩展编码。

## 查询脚本

```sql
SELECT ITEM_CODE FROM item_master WHERE ITEM_CODE IS NOT NULL ORDER BY ITEM_CODE;
```
