p defined?(Set)
p defined?(Time)
p defined?(ENV)
p defined?(STDOUT)
p defined?(RUBY_VERSION)
p defined?(Float::INFINITY)
p defined?(Process::Status)
p defined?(Enumerable)
p defined?(::Random)
p defined?(Rational)
p defined?(String::Nope)
p defined?(Nope)

class DefDiag
  def top_const
    defined?(DEF_DIAG_TOP)
  end
end

DEF_DIAG_TOP = "s"
late = -> { defined?(DEF_DIAG_LATER) }
DEF_DIAG_LATER = 1
p late.call
p DefDiag.new.top_const
