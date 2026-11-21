module ArgsScope
  def a = 1

  module_function :a
end

p ArgsScope.a
