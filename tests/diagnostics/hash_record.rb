def record_title(item)
  item[:title]
end

r = { title: "a", price: 1 }
r[:missing]
r[:price] = "x"
key = :title
r[key]
record_title(r)
record_title({ price: 1, title: "b" })
u = { name: "a", size: 1 }
p r.size
p r
r.class

def record_splat(x)
  [*x].size
end
record_splat(r)
