class CodeError < StandardError
  def initialize(code)
    @code = code
  end
end

raise CodeError, 7
