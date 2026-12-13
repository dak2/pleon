module BlockScope
  module_function

  define_method(:b) { 2 }
end

p BlockScope.b
