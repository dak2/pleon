case [1, 2]
in [*, 2, *] then puts "found"
end
h = { a: 1 }
case h
in { a: 1, **rest } then puts rest
end
