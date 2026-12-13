module PrivateScope
  module_function

  def a = 1

  private

  def b = 2
end

p PrivateScope.a
p PrivateScope.b
