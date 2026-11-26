def foo
  1
end
x = Object
p defined?(@a)
p defined?(foo)
p defined?(x::C)
p defined?(foo.bar::C)
p defined?(String.new)
